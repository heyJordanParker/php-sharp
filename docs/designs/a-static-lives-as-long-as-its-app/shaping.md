# A static lives as long as its app: Shaping

## Questions

1. Add, remove, refactor, or rewrite? Refactor. The native server gets one meaning for a worker, and the per-request copy of statics goes.
2. Which one system Precedent? uWebSockets, which PHP#'s connection and write path already copy (`$SHARP_LOOP/precedents.md`). A uWebSockets `App` belongs to the thread whose event loop runs it, a server that uses more cores runs one `App` on each thread, and every request on that thread shares its `App`, also while one waits. The whole native server copies it, so its threads, apps and state follow the system its sockets follow. uWebSockets is C++ and leaves shared state to the developer, so the rule on statics copies Rust's `static`: set once, changed only through a type built for sharing. The language owner refused FrankenPHP: "We want a SYSTEM precedent & a congruent system ... of a MODERN and FAST server".
3. Which project builds the Capability? PHP#. The native web server in `sharp/runtime` (`server`, `web`, `src/statics.rs`) and the native compiler in `sharp/mago/crates/native` own it, both in the server lane.

## Root cause

Commit `ef79b9a07b8` gives each request a fresh copy of every class's statics and drops it as the request ends, "as on PHP's engine", which is php-fpm's lifetime and not the spec's. It did so because the tasks lane's coroutine change lets a second request run on a thread while the first one waits, so a thread is no longer a worker that serves one request at a time. Nobody decided what a worker is after that change: the spec's "one app in each worker" lost its worker. Further left, the native server has no system precedent for its threads and its apps, so each change borrowed one from PHP: php-fpm's request in `ef79b9a07b8`, then FrankenPHP's worker in revisions 1 to 4 of this design. Both keep a request alone with its statics, which is PHP's share-nothing request and no modern server's: actix-web, Kestrel and Node keep app state shared by the requests in flight, and give one request's state its own scope.

## Energy level

A careful adjustment inside the native server, and one new compile error: a static is set by its initial value alone. No new syntax and no new setting.

## Requirements

| R | Requirement | Status | Source |
|---|-------------|--------|--------|
| R0 | A native web app keeps what it caches in a static across the requests of one worker, so `Sharp.Data` stops rebuilding each table's model on every request | Core goal | "`EntityModel.mappingOf` rebuilds it on every request: about 137,000 of the 1-row page's 240,000 instructions" (first post); the language owner's 100x goal, @th_gwlvcnl6rmd6 |
| R1 | Each request sees what the requests before it on its worker left in a static: a static `Map` filled once is read by the next request | Must-have | "Under php-http each worker's app serves request after request, so each request sees what the last one left" (`docs/spec.md` line 925); first post's Done when |
| R2 | A new compile starts fresh statics | Must-have | "until php-http takes a new compile, which starts a new app in each worker" (`docs/spec.md` line 925) |
| R3 | A static is app state, shared by the requests its app runs, and what one request owns lives in that request's scope, as in the Precedent | Must-have | The language owner: "a SYSTEM precedent & a congruent system ... of a MODERN and FAST server"; `docs/spec.md` gives each request its own scope of scoped services (section 32) |
| R4 | A request that waits on a time or a database frees its thread for other requests | Must-have | "A native web request now waits without holding its worker ... 96 clients get a median of 101 ms, against 803 ms before" (tasks lane builder) |
| R5 | Each request has its own superglobals and request state | Must-have | php# on the DbContext speed thread: "Give each request its own superglobals" |
| R6 | The memory each worker adds is stated | Must-have | "the memory each thread adds is stated" (Done when of the thread on requests that hold their server thread) |
| R7 | No PHP# code reaches a static from two threads at once | Must-have | Follows from refcounts being plain `Cell<i64>` (`sharp/runtime/src/value.rs:49`) and PHP#'s rule that every incorrect way is impossible |
| R8 | The server keeps a fixed number of apps | Must-have | Jarvis on revision 1: the number of apps must be fixed |
| R9 | `docs/spec.md` says what a request sees in a static under the native server | Must-have | Jarvis on revision 1: "A7 changes a rule a developer reads, and the design lists no change" |
| R10 | A request leaves its own value in a static that another request on its thread reads only through a type built for sharing | Must-have | The language owner: "make the CORRECT way the ONLY way"; Jarvis on revision 5: "a request that keeps the signed-in user ... in a static, waits on a query, and reads it back gets another visitor's value"; on revision 6: "Rust changes a `static` only through a type built for sharing" |
| R11 | The whole native server copies one system | Must-have | The language owner: "We want a SYSTEM precedent & a congruent system"; Jarvis on revision 5: "a server copied from two is a mix" |

## Boundaries

- X1: No R without a quoted source, so no Capability nobody asked for.
- X2: No R for a case nobody ever hit.
- X3: The R list of the picked shape is frozen, and a change to it starts here.
- X4: The simplest shape that passes every R wins.
- X5: Every UX R passes the principle that only excellent UX ships.
- X6: The fit check names the Problem the request solves.
- X7: No change to php-http, the PHP engine's host.
- X8: No new language syntax, and no setting beyond the one the Precedent has.

## Shapes

### CURRENT: each request copies the statics

| Part | Mechanism | Flag |
|------|-----------|:----:|
| C1 | `sharp_statics` copies the program's statics object on a request's first use, into `COPIED` | |
| C2 | `pause` takes `COPIED` off the thread with the request and puts it back | |
| C3 | `statics::forget` drops `COPIED` as each request ends | |

### A: a worker is a thread, as uWebSockets', and a static is set once

| Part | Mechanism | Flag |
|------|-----------|:----:|
| A1 | Each server thread holds one app's statics, built on first use, as uWebSockets runs one `App` per thread; a request takes its thread's app as it starts and keeps it to its end | |
| A2 | `COPIED`, `Copied`, `per_request` and `statics::forget` go; `pause` leaves statics alone | |
| A3 | A request cut inside an initial value drops its thread's app, so the next request builds it again; `docs/spec.md` line 925 names one app per server thread | |
| A4 | The analyzer refuses every write to a static or what it holds after its initial value, a static `set` accessor and `via` on a static; the library's shared statics hold `SharedMap` or `SharedWeakMap` | |

### B: a worker is the process

Sketched by a fresh agent.

| Part | Mechanism | Flag |
|------|-----------|:----:|
| B1 | Statics are the program's one global, shared by every thread | |
| B2 | Sound only with all app code on one thread, since refcounts and in-place writes are not atomic | |

### C: a worker is an app a request holds from start to end

| Part | Mechanism | Flag |
|------|-----------|:----:|
| C1 | A worker is one app: one set of compiled statics, `COPIED` today. The server keeps `workers` of them, FrankenPHP's `num`, dealt out over its threads so they hold exactly that many, 2 per CPU unless `[server]` sets it. PHP texts' statics, the globals and the superglobals stay with the request, as today | |
| C2 | Every request that has not started waits in one line for the server, FrankenPHP's channel, and the first idle worker on any thread takes it, building it on first use. The request runs on that worker's thread and holds it through every wait, as `Kept` already carries `COPIED`, and writes its response from there, as a FrankenPHP worker writes to Go's response writer | |
| C3 | A request that ends gives its worker back to the stack instead of dropping it. One that ends by `request-timeout` or the memory budget drops it, as every request's statics are dropped today, so a half-run initial value never reaches the next request | 🟡 |
| C4 | A new compile is a new generation with new threads, so its workers start unbuilt | |
| C5 | `docs/spec.md` line 925 names the native server's workers beside php-http's | |

## Fit check

Problem: a native web app pays for every static cache again on each request.

| R | Requirement, in full | Status | CURRENT | A | B | C |
|---|----------------------|--------|:-------:|:-:|:-:|:-:|
| R0 | A native web app keeps what it caches in a static across the requests of one worker | Core goal | ❌ | ✅ | ✅ | ✅ |
| R1 | Each request sees what the last request of its worker left in a static | Must-have | ❌ | ✅ | ✅ | ✅ |
| R2 | A new compile starts fresh statics | Must-have | ✅ | ✅ | ✅ | ✅ |
| R3 | A static is app state shared by its app's requests; request state lives in the request's scope | Must-have | ❌ | ✅ | ✅ | ❌ |
| R4 | A request that waits frees its thread for other requests | Must-have | ✅ | ✅ | ✅ | ✅ |
| R5 | Each request has its own superglobals and request state | Must-have | ✅ | ✅ | ✅ | ✅ |
| R6 | The memory each worker adds is stated | Must-have | ❌ | ✅ | ❌ | ✅ |
| R7 | No PHP# code reaches a static from two threads at once | Must-have | ✅ | ✅ | ❌ | ✅ |
| R8 | The server keeps a fixed number of apps | Must-have | ❌ | ✅ | ✅ | ✅ |
| R9 | `docs/spec.md` says what a request sees in a static under the native server | Must-have | ❌ | ✅ | ❌ | ✅ |
| R10 | A request leaves its value in a static only through a type built for sharing | Must-have | ✅ | ✅ | ❌ | ✅ |
| R11 | The whole native server copies one system | Must-have | ❌ | ✅ | ❌ | ❌ |

Notes:

- CURRENT fails R0 and R1: the hits page answers `hits 1` three times (the data lane builder's run on the DbContext speed thread).
- CURRENT and C fail R3: both keep a request alone with its statics, PHP's share-nothing request, and C adds a `workers` setting, a request queue and a response written from another thread to do it.
- B fails R7: refcounts are `Cell<i64>` and `hits++` writes in place, so one app on every thread needs atomic counts on every value.
- B fails R10, since any thread's request writes the shared static, and R11, since no server copied runs one app on all threads with plain refcounts. C fails R11: FrankenPHP's worker beside uWebSockets' sockets.
- A passes R10 by A4: nothing a static holds changes except through `SharedMap` and `SharedWeakMap`, as Rust's `static` changes only through a type built for sharing.
- A holds one app per server thread, so its statics take the thread count times one app's (S3). A3 adds the spec's line, so A passes R9.

## Spikes

- S1, cleared by reading: request end runs `destructors::end()`, which ends each object armed on the thread. Only the PHP-text interpreter arms one (`native/src/interpret.rs:1915`), and `docs/spec.md` gives a PHP# class no `__destruct`, so no object in a worker's compiled statics is ever armed. The part that would have kept such objects from their destructor goes from C.
- S2, cleared by reading: a request cut by `request-timeout` or the memory budget ends through the same request end as today, and C3 drops its worker on that path with `statics::forget`, the call that drops every request's statics today.
- S3, for the build's proof: the bytes one app's statics hold after the 1-row DbContext page, and resident memory of that page under 96 clients with C beside CURRENT.

## Picked shape

A, as uWebSockets' threads: one app per server thread, built on first use and kept until a new compile, shared by the requests that thread runs, with a static set by its initial value alone. It passes every R, adds no setting, and moves no request off its connection's thread.
