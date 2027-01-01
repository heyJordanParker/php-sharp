# Eliminate dev port drift, zombie processes, and stale lockfiles

## Request
> 2027-01-01: "in node/js/ts apps there is a LOT of port drift (when a second instance starts for example or when quit takes a while) AND a lot of various zombie processes left , especially during development. how can we make those categorically impossible in php#?"
> 2027-01-01: "three, make sure we won't have the git issues with zombie lock files (our logic & state machines need to be tight)"
- Zero port drift, zombies, or stale lockfiles: kernel-owned `DevLease` (`flock` + `LOCAL_PEERPID`/`SO_PEERCRED` control socket), release-before-drain takeover, `sharp watch` `SHARP_LISTEN_FD` handoff + `waitpid()` reaping, deterministic `http://<slug>.localhost:<port>` dev URLs, and `:0` tests.

## Related requests
> 2027-01-01: Single-process native server and OS parent-bound child lifecycles in `docs/designs/native-server-and-child-lifecycle/design.md`.

## Problem
Starting a second dev instance or restarting during drain causes `EADDRINUSE` or silent port drift (`3000 -> 3001`), breaking OAuth, webhooks, and browser tabs. All projects collide on `:8080`, `sharp watch` drops the socket and kills leader-only on reload, and file-existence lockfiles wedge after `SIGKILL`.

## Why
Every PHP# project always serves on its exact deterministic `http://<slug>.localhost:<port>`, a second dev start replaces the first cleanly in milliseconds (even if hung or draining), `sharp watch` reloads with zero `ECONNREFUSED`, and `SIGKILL` leaves zero stale locks, orphans, or zombies.

## Goal
Make port drift, stale lockfiles, and dev zombies categorically impossible with zero background daemon.

## Current state
- The `sharp` CLI server config (`src/config/server.rs`) defaults every dev project to `127.0.0.1:8080`.
- The `sharp watch` command (`src/commands/watch.rs`) uses `ForegroundProcess` (leader-only kill, no parent-death binding, child re-binds TCP per reload).
- `sharp/runtime/server/src/lib.rs` drains before closing the listener and has no `DevLease` or `SHARP_LISTEN_FD`.

## Root cause
Dev port ownership was unmanaged: projects shared `:8080`, shutdown drained before releasing the listener, and `watch` dropped the socket across restarts.

## Solution
Add shared `DevLease` (`sharp/runtime`, ~250 LOC) used by `sharp-server` (`sharp run`) and `sharp watch` (`tmux`/`postmaster` `flock` + control socket + `systemd` fd inheritance):
1. **Kernel-owned lease (zero stale lockfiles, zero PID-reuse races):**
   - Runtime dir `$XDG_RUNTIME_DIR/sharp/<hash>/` (Linux) or `$TMPDIR/sharp-<uid>/<hash>/` (macOS), `0700`, `<hash> = blake3(canonical_workspace_path)[..16]`.
   - `takeover.lock` and `server.lock` are **never unlinked** (file existence means nothing); ownership is solely kernel `flock(LOCK_EX)` on `O_CLOEXEC` fds (atomically released on `SIGKILL`).
   - Challengers connect to `server.sock`, read kernel-verified `peer_pid` (`LOCAL_PEERPID` / `SO_PEERCRED`), and only signal `-peer_pid` while the socket has no `POLLHUP`.
2. **State machine (`ACQUIRING -> TAKING_OVER -> BINDING -> SERVING -> RELEASING -> DRAINING -> EXITED`):**
   - `ACQUIRING`: `flock(takeover.lock, LOCK_EX)` -> `flock(server.lock, LOCK_EX | LOCK_NB)`; `EWOULDBLOCK` -> `TAKING_OVER`.
   - `TAKING_OVER`: connect `server.sock`, read `peer_pid`, write `TAKEOVER\n`, wait 500 ms for `POLLHUP`; if hung/`SIGSTOP`ed with socket open, `kill(-peer_pid, SIGTERM)` (500 ms) -> `SIGKILL` -> wait `POLLHUP` -> `flock(server.lock, LOCK_EX)` -> `BINDING`.
   - `BINDING`: `unlink(server.sock)` (holds `server.lock`), bind `server.sock` (`O_CLOEXEC`), bind `TcpListener` (`SO_REUSEADDR=1`, `SO_REUSEPORT=0`, `O_CLOEXEC`; `EADDRINUSE` = external process -> fail fast naming PID, never drift), release `takeover.lock` -> `SERVING`.
   - `RELEASING` (**before** draining): close `TcpListener` (< 1 ms) -> close `server.sock` (`POLLHUP`) -> close `server.lock` -> `DRAINING`.
   - `DRAINING` (zero locks, zero listener): drain in-flight (2 s dev cap) + `waitpid()` children -> `EXITED`.
3. **`sharp watch` `SHARP_LISTEN_FD` + deterministic `*.localhost:<port>`:**
   - `sharp watch` holds `DevLease` + `TcpListener`, passes `SHARP_LISTEN_FD` (`FD_CLOEXEC`) to each parent-bound `ProcessGroup` child, and reaps via `waitpid()`.
   - Default dev port: deterministic `blake3(canonical_workspace_path)` in `18000..27999`, announced as `http://<slug>.localhost:<port>` (RFC 6761). Explicit `--urls` / `[server].listen` honored verbatim. `sharp test` always binds `127.0.0.1:0`.

## Ways
| Requirement | CURRENT | A: `flock` + `LOCAL_PEERPID` + `SHARP_LISTEN_FD` + `*.localhost` (picked) | B: `bind()`-as-lock + in-band TCP `SHARP-CTRL` |
| --- | --- | --- | --- |
| Never drifts; replaces hung/`SIGSTOP`ed or draining peer | no | yes | no (`SIGSTOP` hangs TCP) |
| Zero stale lockfiles & PID-reuse races on `SIGKILL` | no | yes | yes |
| Zero `ECONNREFUSED` across `watch` rebuilds | no | yes | no |
| Clean precedent, zero HTTP protocol hacks, zero daemon | no | yes | no |

## User's perspective
Each project starts on its exact `http://<slug>.localhost:<port>` (or `--urls`). Starting a second dev instance cleanly replaces the first on the same port. Ctrl-C, reloads, and `SIGKILL` leave zero stale locks, orphans, or zombies.

## UX
```text
$ sharp watch
Listening on http://billing.localhost:21483
# Second terminal: Replaced previous dev server on http://billing.localhost:21483
```
UX.md diff: none.

## Architecture
Before:
```
watch -> ForegroundProcess -> child binds :8080 (drains before close; EADDRINUSE/ECONNREFUSED)
```
After:
```
watch/run -> DevLease (flock takeover.lock + server.lock + O_CLOEXEC server.sock)
  -> deterministic 127.0.0.1:<18000..27999> (http://<slug>.localhost:<port>)
  -> watch passes SHARP_LISTEN_FD to parent-bound ProcessGroup child + waitpid()
  -> RELEASING closes TcpListener -> server.sock -> server.lock BEFORE draining
```

Boundary rule: `DevLease` owns project dev exclusivity and takeover; `sharp-server` owns `SHARP_LISTEN_FD` intake and release-before-drain.
Refusal checks: `BINDING` refuses external `EADDRINUSE` naming the occupying PID (never auto-increments port).

Five Architect questions:
1. Precedent: `tmux` / `postmaster` (`flock` + Unix control socket) + `systemd` fd inheritance + RFC 6761 `*.localhost`.
2. Whole-system precedent: holds across `sharp/runtime` and the `sharp` CLI.
3. First principles: kernel fds (`flock`, sockets) auto-release on `SIGKILL`; disk lockfiles do not.
4. Today's architecture: builds on `docs/designs/native-server-and-child-lifecycle/design.md`.
5. One simple call: `sharp run` and `sharp watch` take zero new flags.

Files changed: `sharp/runtime/src/lib.rs`, `sharp/runtime/server/src/lib.rs`, and the `sharp` CLI `watch.rs` command and `config/server.rs` (moving under `engine/` with `docs/designs/repo-organization/design.md` and `docs/designs/remove-mago/design.md`).
Decisions added/replaced: none.

### Breadboard
| Place | Affordance | Wired to |
| --- | --- | --- |
| `sharp/runtime` | `DevLease` | `flock(takeover.lock, server.lock)` + `server.sock` (`LOCAL_PEERPID`/`SO_PEERCRED`) |
| `sharp-server` | `SHARP_LISTEN_FD` + release-before-drain | closes `TcpListener` < 1 ms before draining |
| `sharp watch` | supervisor loop | holds `DevLease` + `TcpListener`, passes `SHARP_LISTEN_FD`, reaps via `waitpid` |

## sharp-runtime, `sharp/runtime`
### Capabilities
```diff
- - None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.
+ - Dev servers acquire a kernel-owned `DevLease` (zero stale lockfiles, release-before-drain takeover, `SHARP_LISTEN_FD` handoff, and `waitpid` reaping) so port drift and dev zombies are impossible.
```
### Precedent
`tmux` / `postmaster` (`flock` + Unix control socket) + `systemd` fd inheritance. Deviations: none.
### API
```diff
  - PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `password`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `normalizer`, `var`, `ini`, `ini_file`, `memory`, `version`, `scan`, `signal`, `socket`, `syslog`, `iconv`, `idn`, `grapheme` and `array`.
  - PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
  - The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object, and `shared` the value that variables hold together, as PHP's reference.
  - What compiled code and interpreted code find each other by: `names` declares a function, a class and its methods, and calls one by its name.
  - The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, and answers PHP's `gc_` functions. `any` makes a collection that goes into a `mixed` the array PHP reads it as. `any` puts a collection into a `mixed`: a `List` as the array PHP reads it as, a `Map` and a `Set` as themselves. `builtin` holds PHP's functions as compiled code calls them.
  - What a native test program says to `sharp test`, in `tests`: the tests of its share, then what each one threw.
  - The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `first_process` runs every server's first process, which starts each worker and serves nothing, and `run_replaceable` serves an app from such a worker, so the app's file can be replaced, and a full cache moves the app to a new worker, while it serves.
  - A native web program links `web`, which holds the library, the server and the interpreter, and calls `sharp_serve` with the function that answers a request. What PHP writes while a request is answered is in its response, and a `Console` line or a warning goes to standard output. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`.
+ - Dev server lifecycle, in `dev_lease`: kernel-owned `flock` + `LOCAL_PEERPID`/`SO_PEERCRED` takeover, release-before-drain, and `SHARP_LISTEN_FD`.
```
### Depends on
`libc`, `blake3`, `tokio`.

## Related work
Decisions: none.
Designs: builds on `docs/designs/native-server-and-child-lifecycle/design.md`.
Other projects: none.

## Overlaps
none.

## Verification
- `cargo test -p sharp-runtime --test dev_lease`: takeover during active 1 s request, `SIGSTOP` peer escalation, `SIGKILL` at every state (`ACQUIRING`, `BINDING`, `SERVING`, `DRAINING`), external `EADDRINUSE` fail-fast, and `sharp watch` reload with zero `ECONNREFUSED`, zero `Z` zombies, and zero `PPID=1` orphans.

## Done when
- All `dev_lease`, `sharp watch` socket-handoff, deterministic `*.localhost:<port>`, and `SIGKILL`/`SIGSTOP` tests pass on macOS and Linux.

## Revisions
- rev 2: Removed legacy CLI folder naming to align with `docs/designs/remove-mago/design.md` and `docs/designs/repo-organization/design.md`.
- rev 1: Initial design following approved Shape A + RFC 6761 `*.localhost` proposal.
