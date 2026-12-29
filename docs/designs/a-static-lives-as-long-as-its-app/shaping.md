# Shaping: one native web app per process

## Frame

Problem: a native PHP# web app rebuilds every static and every singleton per request or per thread. `EntityModel.mappingOf` costs about 137,000 of the 1-row DbContext page's 240,000 instructions on every request, because `sharp_statics` copies each class's statics per request (`COPIED`, commit `ef79b9a07b8`). Singletons are built once per worker thread (spec line 9963), so a PHP# singleton cannot hold a count across threads, and `SystemRateLimits` counts in the Rust server instead (spec line 9670).

Who: a developer of a PHP# web app, and the standard library's own caches (`EntityModel.built`, `DbContext.models`, `MetadataCache`, `Antiforgery.issued`, `Hosts.*`).

Language owner's words:
- "okay, that seems like a better shape" (12-29) about php# Neon's answer: "Copy ASP.NET Core / Kestrel whole. Make one process equal one `App`: statics and `singleton`s live app-wide, giving one `EntityModel` cache and a real `ConcurrentMap`. Request-local state lives in `scoped` services. PHP# keeps static writes and `via` on statics with no fake thread-local sharing."
- "without cutting corners OR by overengineering & solving imaginary problems (we want to solve stuff we can prove, not absurd edge cases). I want a clean architecture here." (12-29)
- rev 4: "FrankenPHP absurd"; wants a SYSTEM precedent from a modern fast server.
- "I WANT RAW SPEED"; "make the CORRECT way the ONLY way"; "no PHP" as precedent.

## Root cause

The native server took php-http's worker model: each worker thread starts its own PHP context (`App::start_worker` per thread in `sharp/runtime/server/src/lib.rs`), so "the app" became one per thread (spec line 930: "A host that runs several workers runs one app in each"). That is PHP's ZTS model. `$SHARP_LOOP/precedents.md` already names ASP.NET Core's host for the app's lifetime ("the app is one long-lived process ... the host builds the container once") and HybridCache's "in-process first level shared by every request thread". The runtime's values were then built thread-confined: `holders: Cell<i64>` in `sharp/runtime/src/value.rs` is a plain count, though `sharp/runtime/Precedent.md` names Swift's runtime, whose counts are atomic. Each later revision patched around the per-thread app instead of changing it.

## Requirements

- R0 Each static of a PHP# class, each `static lazy` and each `singleton` is built once per app, and one app runs per server process and compile. Every request on every thread reads the same one.
- R1 No data race: two threads never write, or write and read, the same memory without synchronization. A program PHP# compiles cannot corrupt a value.
- R2 The correct way is the only way: code whose app state two requests could change at once in a way that loses a write is a compile error that names what to write.
- R3 Static writes and `via` on statics stay (Neon's shape).
- R4 Raw speed: the 1-row DbContext page drops by `mappingOf`'s cost, and no request pays a new cost that the measurement doesn't show. Counted in instructions and processor seconds.
- R5 A value one request owns lives in a `scoped` service, unchanged.
- R6 A new compile starts a new app, as IIS's overlapped recycle does (precedents.md, the app host), unchanged.
- R7 Plain PHP files keep PHP's rules: their statics stay confined to their thread's request, unchanged.

## Shapes

### A: ASP.NET Core's one app, on Swift's runtime and Swift 6's rule for shared state

- A1 One app per process: the host builds statics and singletons once, before the first request, on whichever thread starts it, and every worker thread reads them.
- A2 Every counted value's count is atomic, as Swift's `swift_retain` is.
- A3 A static is one slot behind a lock of its own, as Rust's `static X: Mutex<T>` and Swift's `Mutex` (SE-0433) are: a read takes the value and its count under the lock, a write and a compound assignment (`+=`, `??=`, `++`, an element write through it) run read, change and write under it, after the right side is computed. A get-only static and `static lazy` are set once (`OnceLock`, Swift's `static let`), and read with no lock.
- A4 What app state holds is shareable, Swift 6's `Sendable`: a value type, a `readonly` object of shareable fields, or a `synchronized` object. A static or singleton whose type isn't is a compile error naming the three.
- A5 A `synchronized` object runs one call at a time across threads, Orleans' grain, which its rules already copy: a call from another thread pauses its request until the running one ends.

### B: as A, with a count that turns atomic only once a value reaches app state

CPython 3.13's free-threaded build (PEP 703, biased counting): a value counts plainly until it is published to app state, then atomically. Every retain and release tests a flag.

### C: one app per thread (revision 7)

Refused by the language owner: statics per thread break `SharedMap` and `singleton`, and PHP# loses static writes and `via` on statics.

## Fit check

| Req | A | B | C |
| --- | --- | --- | --- |
| R0 | ✅ | ✅ | ❌ |
| R1 | ✅ | ✅ | ✅ |
| R2 | ✅ | ✅ | ✅ |
| R3 | ✅ | ✅ | ❌ |
| R4 | spike S1 | spike S1 | ✅ |
| R5 | ✅ | ✅ | ✅ |
| R6 | ✅ | ✅ | ✅ |
| R7 | ✅ | ✅ | ✅ |

B is a second precedent beside Swift's runtime, and wins only if S1 shows A's atomic counts cost a request something measurable.

## Spikes

- S1 The cost of atomic counts: the native runtime with `holders` atomic (relaxed increment, release decrement with an acquire fence on the last), and with B's flag, against today, on TechEmpower plaintext and the 1-row DbContext page: instructions a request (callgrind) and processor seconds under load, 3 runs each, on the Mac test host and Linux.
