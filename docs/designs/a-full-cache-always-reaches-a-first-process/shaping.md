# A save that fills opcache is served within two seconds: Shaping

## Questions

1. Add, remove, refactor, or rewrite? A removal: the server's second way to move to a new process goes, and every `php-http` server runs under a first process from its start.
2. Which one system Precedent? HAProxy's master-worker mode, which `sharp/runtime/server/src/replace.rs` already names. HAProxy runs the master from the start in that mode, the master alone starts workers, and a worker ends when the master's pipe closes.
3. Which project builds the Capability? PHP#, in `sharp/runtime/server` (Module sapi/http). No Capability or `UX.md` line changes: a save is served as the docs say, every time.

## Cause

A `php-http` server with builds starts as a serving process with no first process. When opcache fills, `move_from_full_cache` starts a successor, retires, drains its connections, and only then starts itself again as the successor's first process (`become_supervisor`, after `finish_in_flight` in `lib.rs`). For that whole drain, the successor's parent is a process that throws SIGUSR2 away (`libc::SIGUSR2 => {}` in `stop_on_signal`). When the successor's own cache fills, it sends SIGUSR2, `move_to_successor` returns true without any answer, and `follow_builds` counts the build as taken. The server serves the save before until the next save.

The decision behind it: the server has two ways to move to a new process, a SIGUSR2 to a first process, and a successor it starts itself, and the second way turns into the first one only after a drain whose length a request decides.

A second, narrow window: `supervise` handles a SIGUSR2 before it reads the newest worker's ready byte, so an ask within 10 ms of `tell_ready` is dropped too.

The bugs lane reproduced the drain window twice out of two (@th_ii75m5v7kl7p-94iupj): `pid 35735: SIGUSR2 ignored, this process is not the first process`.

A third fault of the same decision: on the Mac, killing the first process leaves its workers serving, because nothing tells a worker that its first process ended.

## Energy level

Narrow. The language owner said: "own this", "clean it up properly".

## Requirements

| R | Requirement | Status | Source |
|---|-------------|--------|--------|
| R0 | A developer who saves while `php-http` runs gets the new build served within 2 s, also the save that fills opcache and every save after it | Core goal | The test `saves_that_fill_opcache_move_the_server_to_a_new_process`; Done when of @th_ii75m5v7kl7p |
| R1 | A request in flight on any process finishes, as it does today | Must-have | Take nothing away |
| R2 | A container whose first process is the server keeps one process ID for its life | Must-have | `replace.rs` module doc |
| R3 | One way to move to a new process | Must-have | "make the CORRECT way the ONLY way" |
| R4 | A stopped or killed first process leaves no worker serving | Must-have | The bugs lane's repro: a stray server after each run |
| R5 | No retry, wait or guard around a lost ask | Must-have | Fix the cause, once |

## Shapes

### A: every server runs under a first process from its start (HAProxy master-worker)

| Part | Mechanism |
|------|-----------|
| A1 | `php-http` with builds starts as `run_replaceable` does: `supervise` binds, starts one worker, and serves nothing. The worker follows builds. |
| A2 | A full cache is always a SIGUSR2 to the first process, which exists from the start, so the ask is never dropped. `start_successor`, `become_supervisor`, `supervise_successor`, `SUCCESSOR`, `SUCCESSOR_ID` and `SUPERVISED` go, with the drain-then-exec branch after `finish_in_flight`. |
| A3 | `supervise` reads the newest worker's ready byte before it handles a SIGUSR2, so an ask right after `tell_ready` starts a successor. |
| A4 | Each worker holds the read end of a pipe whose write end only the first process holds, as HAProxy's master pipe. A worker whose pipe closes stops as at SIGTERM, finishing its requests within `shutdown-timeout`. |
| A5 | Every first process watches its own file, as a replaceable app's does today. For `php-http` that is its binary, which a save never touches, so its workers take builds and an upgrade moves it. |

### B: keep both ways, and make the ask answered

| Part | Mechanism |
|------|-----------|
| B1 | A worker asks over a socket and waits for "started" or "refused"; `move_to_successor` returns false on "refused", and `follow_builds` takes the build at its next read. |
| B2 | A draining process answers "refused" until it became the first process. |

B serves a full cache for a whole drain, keeps two ways, and leaves R4 open.

## Fit check

| Req | Requirement | Status | A | B |
|-----|-------------|--------|---|---|
| R0 | New build served within 2 s, every save | Core goal | ✅ | ❌ |
| R1 | Requests in flight finish | Must-have | ✅ | ✅ |
| R2 | One process ID for the container | Must-have | ✅ | ✅ |
| R3 | One way to move | Must-have | ✅ | ❌ |
| R4 | No worker outlives its first process | Must-have | ✅ | ❌ |
| R5 | No retry around a lost ask | Must-have | ✅ | ❌ |

**Notes:**
- B fails R0: the build waits for the drain, up to `shutdown-timeout`, when a request is slow.
- B fails R5: taking the build at the next read is a retry around an ask that can be refused.

## Selected shape

A. It deletes the second way and its three faults with it, and copies HAProxy whole. It costs one process per server that serves nothing, a few MB.

## Ways, as the design weighed them

| What is wanted | CURRENT | A: always a first process | B: answer the ask |
|---|---|---|---|
| Every save served within 2 s | no | yes | no |
| Requests in flight finish | yes | yes | yes |
| One process ID per container | yes | yes | yes |
| One way to move | no | yes | no |
| No worker outlives its first process | no | yes | no |
| No retry around a lost ask | yes | yes | no |

CURRENT fails the first row in the bugs lane's runs. B keeps the drain, so a slow request delays the build up to `shutdown-timeout`, and its later read is a retry.
