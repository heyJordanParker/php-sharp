# Run single-process native servers and reap every child process on exit

## Request
> 2027-01-01: "I had like 20 php-http processes fucking up my mac's connectivity & performance & blocking my internet; what the fuck was that & why? they all used like 70% CPU each"
> 2027-01-01: "why the fuck do we have ANY http process that: 1. is called php-anything (our language is called php# & our stuff should be called sharp) 2. is THAT heavy?"
> 2027-01-01: "I want everything in php#, everything ABSURDLY fast, and everything clean & tracking from first precedent ... Also show me the before & after of the API"
- `php-http` / `php-anything`: supersedes `docs/decisions/101-php-http.md` with standalone native app binaries and single-process `sharp-server` (deleting `replace.rs` double-forking and fixing the `accept()` spin).
- `everything in php#` / `first precedent`: pure PHP# `ChildProcess.sharp` (`Disposable`), Go `net/http` single-process server, Rust `tokio::process` (`kill_on_drop`), and OS tree-wide death-pipe (`SHARP_OWNER_FD`).

## Related requests
> 2027-01-01: Retire `php-http` in `docs/designs/repo-organization/design.md`.

## Problem
Orphaned `php-http` processes survive crashes and `SIGKILL` at `PPID=1`, double-fork workers, and spin at up to 70% CPU on socket errors. On 2027-01-01, 28 `php-http` processes (4 at `PPID=1`, up to 56% CPU) degraded a MacBook for 37 hours.

## Why
Every PHP# server, worker, and CLI runs as one ~1.5 MB native process at 0% idle CPU and never leaks orphan children on return, throw, timeout, or parent `SIGKILL`.

## Goal
Everything in PHP#, absurdly fast, clean, and tracking from first precedent.

## Current state
- `sharp/runtime/server/src/lib.rs:1884` loops without backoff/exit on non-`WouldBlock` `accept()` errors (`EMFILE`/`ENFILE`/`EBADF`), spinning at 100% CPU.
- `sharp/runtime/server/src/replace.rs` and `sharp/runtime/web/src/lib.rs` double-fork every server (`first_process` + worker).
- `sharp/runtime/src/child.rs`, `sharp/runtime/src/process.rs`, and `sharp/mago/crates/extension-api/src/process_group.rs` lack OS parent-death binding.
- `ChildProcess` is not `Disposable`, `SystemProcess.kill()` signals only the leader PID, `waitFor()` polls via `usleep(1_000)`, and `ChildProcess.sharp` uses `global.strpos`/`substr`/`rtrim`.

## Root cause
Four choices combined: keeping `php-http` instead of standalone native binaries; embedding self-replace double-forking (`replace.rs`) in `sharp-server`; ignoring non-`WouldBlock` `accept()` errors; and treating child processes as unmanaged handles instead of `Disposable`, process-group-scoped, OS parent-bound resources.

## Solution
Delete `replace.rs` so `sharp-server` runs single-process with `SIGTERM` drain, backing off on `EMFILE`/`ENFILE` and exiting on `EBADF`/`EINVAL`. Share one OS parent-bound process-group spawn primitive across `sharp/runtime` and `sharp/mago` (replacing `ForegroundProcess`): every non-detached spawn inherits a kernel death-pipe fd (`SHARP_OWNER_FD`, kept open across `setpgid(0, 0)` so nested groups like `sharp test` `PG1` -> `SystemProcess.start` `PG2` cannot escape) plus Linux `PR_SET_PDEATHSIG(SIGTERM)` + `getppid()`. On owner exit/`SIGKILL`, every descendant group receives `EOF` at 0% CPU and kills `-pgid` (`detached: true` opts out outside `sharp test`; never inside `sharp test`). Make `ChildProcess : Disposable` (killing `-pid` and reaping via `waitpid`), add `Drop` to `sharp/runtime/src/child.rs` `Process`, use kernel waits, and write `ChildProcess.sharp` in pure PHP#.

## Ways
| Requirement / Capability | CURRENT | A: Rename + `--replaceable` | B: Single-process + OS parent-bound + Disposable |
| --- | --- | --- | --- |
| No `php-http` or double-fork | no | no | yes |
| Zero `accept()` CPU spin | no | yes | yes |
| Zero `PPID=1` orphans on `SIGKILL` | no | yes | yes |
| Compile-time `using` enforcement | no | yes | yes |
| Event-driven wait (0% CPU) | no | yes | yes |
| Pure PHP# `ChildProcess.sharp` | no | no | yes |
| Opt-out daemons (`detached: true`) | yes | yes | yes |

- `CURRENT` fails: 28 `php-http` processes, 4 `PPID=1` orphans, `accept()` hot spin, 1 ms polling.
- Way A fails: renaming `php-http` to `sharp-host` and keeping `--replaceable` preserves two non-precedent layers.

## User's perspective
Callers write `using worker = this.process.start("worker");` and never leak children on throw, return, or `SIGKILL`. Daemons pass `detached: true`. Servers run as one native process at 0% idle CPU. Missing `using` fails `sharp check` (`unowned-disposable`).

## UX
1. Caller runs `using worker = this.process.start("worker");` (missing `using` fails `sharp check`).
2. Return or throw calls `worker.dispose()`, signaling `-pid` and reaping the group.
3. Parent `SIGKILL` triggers OS kernel reaping (zero `PPID=1` orphans).
4. `sharp run` starts one process; `SIGTERM` drains requests and exits.

UX changes: `Process.start` adds `bool detached = false` (approved); `ChildProcess` implements `Disposable` (approved). UX.md diff: none.

## Architecture
Before:
```
app -> php-http (77 MB) -> replace.rs first_process() [double-fork] -> accept() spins
    -> Process.start() -> proc_open (no Disposable, no parent-death, 1ms usleep, leader-only kill)
```
After:
```
native binary (~1.5 MB) -> sharp_server::run() [single process, SIGTERM drain, accept() backoff/exit]
    -> Process.start(..., detached: false) -> ChildProcess : Disposable
       -> shared spawn (setpgid + Linux PR_SET_PDEATHSIG / macOS kqueue/death-pipe)
       -> dispose()/kill() signals -pid; wait() uses kernel kqueue/epoll/tokio::process
```

Boundary rule: `sharp-server` serves HTTP; systemd/containers supervise restarts. One shared spawn primitive in `sharp/runtime` owns process groups and parent-death binding.
Refusal checks: `unowned-disposable` rejects unowned `Process.start(...)` results.

Five Architect questions:
1. Precedent: Go standalone binaries + `net/http`; Rust `tokio::process` (`kill_on_drop`) + .NET `IDisposable`.
2. Whole-system precedent: holds across `sharp/runtime`, `Sharp.System`, and `sharp/mago/crates/extension-api`.
3. First principles: one server is one OS process; a child's lifetime binds to its `Disposable` handle and parent PID unless `detached: true`.
4. Today's architecture: `replace.rs` and `proc_open` worked around missing native binaries and OS binding; this deletes `replace.rs` and uses OS primitives directly.
5. One simple call: `Process.start(program, arguments, detached: false)` covers bound children and daemons; `dispose()` and `kill()` both signal `-pid`.

Files deleted: `sharp/runtime/server/src/replace.rs`.
Files changed: `sharp/runtime/server/src/lib.rs`, `sharp/runtime/web/src/lib.rs`, `sharp/runtime/src/child.rs`, `sharp/runtime/src/process.rs`, `sharp/mago/crates/extension-api/src/process_group.rs`, `sharp/composer/library/Sharp/System/{Process,ChildProcess,SystemProcess}.sharp`, `sharp/composer/library/Sharp/Testing/FakeProcess.sharp`.
Decision replaced: supersedes `docs/decisions/101-php-http.md`: every PHP# CLI, worker, and web app compiles to a standalone native binary; `sharp-server` runs single-process with `SIGTERM` drain, leaving zero-downtime restarts to systemd or containers.

### Breadboard
| Place | Affordance | Wired to |
| --- | --- | --- |
| `Sharp.System.Process` | `start(program, arguments, detached)` | `SystemProcess.start` -> shared OS parent-bound spawn |
| `Sharp.System.ChildProcess` | `dispose()` / `kill()` | `kill(-pid)` + `waitpid` |
| `Sharp.System.ChildProcess` | `wait(timeout)` | kernel `kqueue` / `epoll` / `tokio::process::Child::wait` |
| `sharp-server` | `accept()` loop | backoff on `EMFILE`/`ENFILE`, exit on `EBADF`/`EINVAL` |

## sharp-runtime, `sharp/runtime`
### Capabilities
```diff
- - None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.
+ - A native web server runs as one single process with graceful SIGTERM drain and bounded accept() error handling.
+ - Spawned child processes bind to parent death by default and wait via kernel events at 0% idle CPU.
```
### Precedent
Go `net/http` and Rust `tokio::process`. Deviations: none.
### API
```diff
  - PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `password`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `normalizer`, `var`, `ini`, `ini_file`, `memory`, `version`, `scan`, `signal`, `socket`, `syslog`, `iconv`, `idn`, `grapheme` and `array`.
  - PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
  - The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object, and `shared` the value that variables hold together, as PHP's reference.
  - What compiled code and interpreted code find each other by: `names` declares a function, a class and its methods, and calls one by its name.
  - The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, and answers PHP's `gc_` functions. `any` makes a collection that goes into a `mixed` the array PHP reads it as. `any` puts a collection into a `mixed`: a `List` as the array PHP reads it as, a `Map` and a `Set` as themselves. `builtin` holds PHP's functions as compiled code calls them.
  - What a native test program says to `sharp test`, in `tests`: the tests of its share, then what each one threw.
- - The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `first_process` runs every server's first process, which starts each worker and serves nothing, and `run_replaceable` serves an app from such a worker, so the app's file can be replaced, and a full cache moves the app to a new worker, while it serves.
+ - The HTTP server, in `server`: `run` serves an `App` in a single process over HTTP/1.1 and HTTP/2 on TLS, with graceful `SIGTERM` drain and backoff/exit on `accept()` errors.
+ - Process spawning, in `child` and `process`: spawns each child in its own process group bound to parent death (`PR_SET_PDEATHSIG` / `kqueue`) unless `detached`, kills `-pid`, and waits via kernel events.
  - A native web program links `web`, which holds the library, the server and the interpreter, and calls `sharp_serve` with the function that answers a request. What PHP writes while a request is answered is in its response, and a `Console` line or a warning goes to standard output. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`.
```
### Depends on
`tokio`, `h2`, `rustls`, `libc`.

## Sharp.System, `sharp/composer/library/Sharp/System`
### Capabilities
```diff
  - A command's last argument can take several values.
+ - A developer can start a child process with `using` so return, exceptions, and parent SIGKILL reap its entire process group, or pass `detached: true` for daemons.
```
### Precedent
.NET `System.Diagnostics.Process` + `IDisposable`. Deviation: kills `-pid` and binds to parent death by default.
### API
```diff
  public effect abstract class Process {
-     public abstract ChildProcess start(string program, List<string> arguments = []);
+     public abstract ChildProcess start(string program, List<string> arguments = [], bool detached = false);
  }
- public synchronized class ChildProcess {
+ public synchronized class ChildProcess : Disposable {
      public async void kill();
      public async int wait(Duration? timeout = null);
+     public void dispose();
  }
```
### Depends on
`Sharp.Disposable`, `Sharp.Time.Duration`, `sharp-runtime`.

## extension-api, `sharp/mago/crates/extension-api`
### Capabilities
```diff
+ - Every CLI child process spawned via `process_group` is bound to parent death so `SIGKILL` leaves no orphans.
```
### Precedent
Cargo and Bun subprocess lifecycle management. Deviations: none.
### API
```diff
+ - `process_group`: delegates to `sharp/runtime`'s shared parent-bound process-group spawn primitive.
```
### Depends on
`sharp/runtime`.

## Related work
Decisions: supersedes `docs/decisions/101-php-http.md`; builds on `docs/decisions/063-console-and-process-effects.md`.
Designs: complements `docs/designs/repo-organization/design.md` and `docs/designs/server-connection-hot-path/design.md`.
Other projects: none.

## Overlaps
`sharp/runtime/src/child.rs`, `sharp/runtime/src/process.rs`, and `sharp/mago/crates/extension-api/src/process_group.rs` all spawned children independently; `sharp/runtime`'s shared spawn primitive owns process-group and parent-death binding now.

## Verification
- `cargo test -p sharp-server`: single-process `run`, `SIGTERM` drain, `EMFILE` backoff, `EBADF` exit, `replace.rs` removed.
- `cargo test -p sharp-runtime --test process`: parent `SIGKILL` reaps child + grandchild within 200 ms (zero `PPID=1` orphans); `detached: true` survives; `wait()` uses 0% idle CPU.
- `sharp test --filter ChildProcess`: `using` kills `-pid`, `unowned-disposable` rejects bare `process.start(...)`, zero `global.` string calls in `ChildProcess.sharp`.

## Done when
- `sharp/runtime/server/src/replace.rs` is deleted and `rg "first_process|run_replaceable" sharp/` returns zero matches.
- `cargo test -p sharp-server` and `cargo test -p sharp-runtime --test process` pass.
- `ChildProcess : Disposable`, `Process.start(..., bool detached = false)`, pure PHP# `ChildProcess.sharp`, and `sharp test` pass.

## Revisions
- rev 2: Added tree-wide `SHARP_OWNER_FD` death-pipe (survives `setpgid`), non-escapable `sharp test`, replaced `ForegroundProcess`, and added `Process` `Drop` reaping.
- rev 1: Initial design following approved shift-left proposal.
