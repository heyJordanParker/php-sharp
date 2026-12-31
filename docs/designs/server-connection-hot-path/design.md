# Native web server handles connections without per-request locks or idle buffers

## Request
> explore the best ideas from those worktrees & see how can we can graft the best parts to php#; open up new tickets, shape them, design them, and help orchestrate them. Get those speed improvements in our main engine.
(2026-12-31)

- "graft the best parts to php#": port the verified, modular server hot-path optimizations from `origin/goal-b` (`b90de548b32`, `8da5ef1375c`, `1ac25374d0d`, `183ed2d2ac6`) into `sharp/runtime/server/src/lib.rs`.
- "Get those speed improvements in our main engine": cut per-request instructions, lock contention, connection stack size, idle memory, and startup latency on the native HTTP server without changing any public API or specimen behavior.

## Related requests
- Request throughput and instruction count are tracked by `benchmark/runtime.sh`, `benchmark/web.sh`, and `sharp-perf collect request` (`benchmark/sharp-perf/src/collector/request.rs`).

## Problem
Every HTTP/1.1 request on `sharp/runtime/server/src/lib.rs` currently pays avoidable synchronization, stack, and memory costs:
- `read_by` allocates a fresh `tokio::time::timeout_at` on every socket read, taking Tokio's global timer-wheel lock per request.
- `connection` recreates and polls `generation.closing.notified()` on every keep-alive loop iteration, taking the shared `Notify` lock across worker threads on every request.
- `refuse` holds a 16 KiB `[0; 16 * 1024]` drain array inline on the `connection` async state machine, bloating every connection future's frame.
- Plain HTTP/1.1 connections carry TLS handshake and HTTP/2 state inline in the connection future.
- Idle keep-alive connections retain their read buffer (`Vec<u8>`) between requests.
- Worker threads start before the process file-descriptor table is sized, so each kernel table expansion stalls all processors during startup (22 ms vs 2 ms on `goal-b`).

## Why
Cutting these per-request and per-connection overheads reduces `instructions_per_request`, eliminates cross-thread lock contention under concurrency, lowers peak resident memory on idle keep-alive connections, and drops server startup time from 22 ms to 2 ms.

## Goal
Make native PHP# web serving faster and leaner than Rust (`axum`) on CPU time, peak RAM, and instructions per request.

## Current state
On `origin/master`, `sharp/runtime/server/src/lib.rs` creates a new `timeout_at` in `read_by` (line 1538), re-registers `generation.closing.notified()` on every iteration of `connection` (line 1887), keeps `[0; 16 * 1024]` inline inside `refuse` (line 1723), keeps TLS/h2 state inline on plain connections, retains read buffers while idle, and starts worker threads without pre-sizing the process descriptor table in `stop_on_signal` (line 2509).

## Root cause
Connection lifecycle primitives (timers, shutdown notification, refusal draining, TLS/h2 framing, read buffers, and descriptor-table sizing) were written inline per request instead of amortized per connection or isolated to cold paths.

## Solution
Port four clean, self-contained `origin/goal-b` commits into `sharp/runtime/server/src/lib.rs`:
1. `b90de548b32`: Pre-size the descriptor table once in `stop_on_signal` via `make_room_for_descriptors()` (`fcntl(2, F_DUPFD_CLOEXEC, 1000)` then `close`), and give each connection one reusable `Timer(Pin<Box<tokio::time::Sleep>>)` whose deadline resets only when needed.
2. `8da5ef1375c`: Pin `generation.closing.notified()` once per connection and poll it only on initial registration or once `generation.closing()` is true (`!waits || generation.closing()`).
3. `1ac25374d0d`: Move the 16 KiB refusal drain loop into a `#[cold] #[inline(never)] fn drain(transport: &Transport)` helper and box cold TLS/HTTP/2 branches so plain HTTP/1.1 connection futures stay small.
4. `183ed2d2ac6`: Release a connection's empty read buffer while waiting between keep-alive requests so idle connections hold no read buffer.

## Ways
| Requirement / Capability | CURRENT | Port goal-b server commits | Custom epoll server |
| --- | --- | --- | --- |
| Eliminate per-request timer and notify locks | no | yes | yes |
| Keep plain HTTP/1.1 futures free of TLS/h2/16 KiB stack | no | yes | yes |
| Release read buffers on idle keep-alive connections | no | yes | yes |
| Pre-size fd table for 2 ms worker startup | no | yes | yes |
| Keep Kestrel-precedent Tokio/h2/rustls HTTP server intact | yes | yes | no |

`CURRENT` fails on locks, frame size, idle memory, and startup latency. A custom epoll server breaks the Tokio/h2/rustls architecture and duplicates HTTP/2 and TLS handling.

## User's perspective
Native PHP# web binaries start faster (2 ms instead of 22 ms), serve more requests per second with lower CPU per request, and use less RAM per idle connection. No CLI flags, config keys, or PHP# code change.

## UX
None. Internal server runtime optimization only.

## Architecture
Before:
```
stop_on_signal -> spawn workers -> kernel grows fd table under contention (22 ms)
connection loop -> new timeout_at (global timer lock)
                -> new closing.notified() (shared Notify lock)
                -> inline 16 KiB refuse buffer + inline TLS/h2 state
                -> holds read Vec<u8> while idle
```

After:
```
stop_on_signal -> make_room_for_descriptors() (fcntl F_DUPFD_CLOEXEC 1000) -> spawn workers (2 ms)
connection     -> 1 Timer(Pin<Box<Sleep>>) for connection life
               -> 1 pinned closing.notified(), polled only when !waits || generation.closing()
               -> cold #[inline(never)] drain() + boxed TLS/h2 paths
               -> read buffer released while waiting between keep-alive requests
```

Boundary rule: all changes stay inside `sharp/runtime/server/src/lib.rs`, preserving `sharp/runtime/server/src/steps.rs` and the `App` trait unchanged.

Answers to the five architecture questions:
1. Precedent: preserves Kestrel's HTTP/1.1 + HTTP/2 + TLS lifecycle on Tokio (`sharp/runtime/Module.md`).
2. Module precedent holds: `sharp/runtime` remains the Swift-style native runtime with Kestrel-modeled server semantics.
3. First principles: a connection has one lifetime, one active deadline at a time, and one shutdown signal; none of these belong per request.
4. Current architecture supports this directly inside `sharp/runtime/server/src/lib.rs` with zero workarounds.
5. Public API (`sharp_server::run`, `run_replaceable`, `App`, `Request`, `Response`, `Settings`) is unchanged.

Files changed:
- `sharp/runtime/server/src/lib.rs` (modified; note `origin/master` has `steps.rs` and `11d8b041923` response-write pacing, which remain intact).

### Breadboard
none

## sharp-runtime, `sharp/runtime`
### Capabilities
```diff
 - None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.
```

### Precedent
- The values and the library linked into each program: Swift's runtime.
- PHP's functions: PHP's own. A function PHP answers from a C library calls that library, and any other is PHP's algorithm in Rust.
- `normalizer_normalize`, which PHP answers from ICU: the `unicode-normalization` crate, since ICU is C++ that no static native program links.
- Deviations: none.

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
```

### Depends on
- `mago-native`'s interpreter, which `web` holds.
- PCRE2, the copy PHP's engine compiles in ext/pcre/pcre2lib.
- tokio, h2 and rustls, which the server runs on.
- bionic's and StringZilla's memory functions on x86-64, and Arm Optimized Routines on arm64, which a program on musl links as `memcpy`, `memmove`, `memset` and `memcmp`.
- unicode-normalization, the crate that answers `normalizer_normalize`.
- libmbfl and php_unicode.c, the copies PHP's engine compiles in ext/mbstring.

## Related work
Decisions: none.
Designs: `docs/designs/speed-request-noise-floor/design.md` (sets `SPEED_REQUEST` comparison bars).
Other projects: none.

## Overlaps
none

## Verification
- Unit and integration tests in `sharp/runtime/server`: `cargo test --manifest-path sharp/runtime/Cargo.toml -p sharp-server` passes all HTTP/1.1, HTTP/2, TLS, timeout, graceful shutdown, and response-pacing tests.
- `SPEED_REQUEST` scenario (`benchmark/sharp-perf/src/collector/request.rs`, `SHARP_PERF_WINDOW=200:3000`, bar `GROWTH = 1.015` on `instructions_per_request` for `benchmark/runtime/app/Web.sharp`): instructions per request must drop strictly below `origin/master` (target: eliminate timer and notify overhead; `goal-b` cut startup from 22 ms to 2 ms and contributed to beating `axum` on web throughput).
- `SPEED` scenario (`benchmark/speed.php`, bar `INSTRUCTION_GROWTH = 1.001` / `FAILING_GROWTH = 1.01` / `MEMORY_GROWTH = 1.029`): no compiler regression.

## Done when
- All four `origin/goal-b` server optimizations (`b90de548b32`, `8da5ef1375c`, `1ac25374d0d`, `183ed2d2ac6`) are cleanly ported onto `origin/master`'s `sharp/runtime/server/src/lib.rs` without regressing `steps.rs` or response-write pacing (`11d8b041923`).
- `cargo test --manifest-path sharp/runtime/Cargo.toml -p sharp-server` passes.
- `sharp-perf collect request` shows lower `instructions_per_request` than `origin/master`, and idle keep-alive connections hold no read buffer.

## Revisions
- rev 1: Initial design porting `origin/goal-b` server hot-path commits (`b90de548b32`, `8da5ef1375c`, `1ac25374d0d`, `183ed2d2ac6`) onto `origin/master`.
