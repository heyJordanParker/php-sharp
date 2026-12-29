# One app serves every request of a native web server

## Request

> okay, that seems like a better shape (12-29)

The shape is php# Neon's: "Copy ASP.NET Core / Kestrel whole. Make one process equal one `App`: statics and `singleton`s live app-wide ... Request-local state lives in `scoped` services. PHP# keeps static writes and `via` on statics." The host is A1, static writes A3, `via` A4.

> we want to solve stuff we can prove, not absurd edge cases. I want a clean architecture here. (12-29)

Each part ends a cost or a fault measured or read in the code. Revision 7's `SharedMap` and `SharedWeakMap` go, and no `ConcurrentMap` comes: a static's own lock and a `synchronized` class already give shared state its one way.

## Related requests

> I WANT RAW SPEED

> make the CORRECT way the ONLY way

## Problem

`Sharp.Data` keeps each table's model in the static `EntityModel.built`. The native server copies every static per request, so `EntityModel.mappingOf` costs about 137,000 of the 1-row DbContext page's 240,000 instructions, on every request. A singleton is built once per worker thread, so a PHP# singleton can't count across threads, and `SystemRateLimits` counts in the Rust server instead (spec line 9670).

## Why

A cache a developer keeps in a static or a singleton is built once and serves every request, as in an ASP.NET Core app.

## Goal

The language owner's goal of a PHP# that runs up to 100 times faster.

## Current state

Each worker thread starts its own app (`App::start_worker`, `sharp/runtime/server/src/lib.rs`), builds its singletons, and copies each class's statics into each request (`COPIED`, `sharp/runtime/src/statics.rs`), dropped as the request ends.

## Root cause

The native server took php-http's worker model, PHP's ZTS: each worker thread runs its own PHP context, so the app became one per thread (spec line 930: "A host that runs several workers runs one app in each"). `$SHARP_LOOP/precedents.md` names ASP.NET Core's host for the app's lifetime, which builds the container once per process. The runtime's values were built for one thread (`holders: Cell<i64>`, `sharp/runtime/src/value.rs`), though `sharp/runtime/Precedent.md` names Swift's runtime, whose counts are atomic. Revisions 1 to 7 each patched around the app per thread.

## Solution

The native server runs one app per process and compile, as ASP.NET Core's host does: it builds the statics and singletons once, and every worker thread serves from them. Values count atomically, as Swift's do. What app state holds follows Swift 6's `Sendable`: a value, a `readonly` object or a `synchronized` object. A static's write takes that static's own lock.

## Ways

| Wanted | CURRENT | A: one app, atomic counts | B: one app, counts atomic once shared | C: one app per thread |
| --- | --- | --- | --- | --- |
| A static cache lasts across requests and threads | no | yes | yes | no |
| A singleton is one per app | no | yes | yes | no |
| Static writes and `via` stay | yes | yes | yes | no |
| No data race compiles | yes | yes | yes | yes |
| No new cost a request pays | yes | S1 | S1 | yes |

C was revision 7, which the language owner refused. B copies CPython 3.13's biased counting beside Swift's runtime, a second precedent, so it wins only if spike S1 shows that A's atomic counts cost a request something. S1: SPIKE RESULT.

## User's perspective

A developer keeps a cache in a static or a singleton, and the app builds it once. A static that holds a plain changeable object is a compile error that names the three things it may hold. Plain PHP files keep PHP's rules.

## UX

```text
$ sharp check
error: `Prices.rules` holds a `RuleSet`, which every thread of the app shares,
       and a `RuleSet` can be changed
  --> app/Prices.sharp:4:5
help: hold a value, a `readonly RuleSet`, or make `RuleSet` synchronized
```

The same error names a `singleton` of such a class, and a static's `via` behavior of one. `Web.hits += 1;` compiles, and two threads never lose an increment. Spec line 930 says "Under the native server one app serves every thread of the process" in place of "A host that runs several workers runs one app in each", line 9963 "The app builds its singletons once, before the server takes a request", and line 9670 loses its sentence on singletons per thread.

## Architecture

```mermaid
flowchart TB
  server["server: one generation per compile"] -->|builds once| app["app: statics and singletons"]
  server -->|N threads| worker["worker thread: event loop, requests, scoped services"]
  worker -->|reads| app
```

- A1 `Generation::start` builds the app once, its singletons included, before its threads take a request. A thread's `start` sets up only that thread. A new compile builds a new app, and the old one ends with its last request.
- A2 `holders` becomes an `AtomicI64`: a relaxed increment, and a release decrement with an acquire fence before the free, as `swift_release` does. The uniqueness test before an in-place change, `holders() > 1` in `own` (`value.rs` lines 332 and 763), loads with `Acquire`, as Swift's `isUniquelyReferenced` does, so a holder sees every read the last other holder made before it let go. Compiled code that changes or tests a count inline does the same.
- A3 Every static runs its initial value on first use, as `docs/spec.md` line 925 says, so a class nobody uses runs nothing at start. A get-only static and `static lazy` are a `OnceLock` of the value, read with no lock. A static with storage is a `OnceLock` of an `RwLock` slot: reads on all threads share the read lock, so `EntityModel.built` and `DbContext.models`, read on every request, never queue. A write, a compound assignment, `++` and an element write through it take the write lock for read, change and write, after the right side is computed, which PHP computes first. The lock covers only the slot's read or swap and a built-in value's or collection's change. It is never held across user code: a `via` behavior, a callback, or anything that can call back into the static or pause its request runs outside it.
- A4 The analyzer in `sharp/mago` refuses a static, a `singleton` and a static's `via` behavior whose type isn't shareable: a value type, a `readonly` object of shareable fields, or a `synchronized` object, with UX's error. Its Capabilities and API stay as they are.
- A5 A `synchronized` object runs one call at a time across threads, sync and async, Orleans' grain as its rules copy: a call from another thread pauses its request until the running call ends.
- A6 Object handles take their numbers from one counter per process, and the cycle collector leaves app state alone, which lives until its count ends or its app does.
- A7 In the library, `EntityModel.built` and `DbContext.models` hold readonly models, `Antiforgery.issued` becomes a scoped service, and `MetadataCache` becomes `synchronized`. `Hosts.*` pass as they are.
- A8 `per_request`, `COPIED`, `Copied` and `statics::forget` go. Plain PHP statics stay per request, under PHP's rules.

1. Each part copies one precedent: ASP.NET Core's host, Swift's runtime and `Sendable`, and Orleans for `synchronized`.
2. Each Module's Precedent holds, and the runtime now copies Swift's whole.
3. One app per process holds each static and singleton once, and a request holds only its scope.
4. The app per thread worked around the host's precedent, and A1 changes it.
5. A developer writes a static, a singleton and a `synchronized` class as before.

### Breadboard

none

## The native runtime, `sharp/runtime`

### Capabilities

- None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.

Unchanged.

### Precedent

Swift's runtime, atomic counts included, which it now copies whole.

### API

- unchanged: PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `password`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `normalizer`, `var`, `ini`, `ini_file`, `memory`, `version`, `scan`, `signal`, `socket`, `syslog`, `iconv`, `idn`, `grapheme` and `array`.
- unchanged: PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
- changed: The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object, and `shared` the value that variables hold together, as PHP's reference. <ins>Each count is atomic, so any thread may hold a value.</ins>
- unchanged: What compiled code and interpreted code find each other by: `names` declares a function, a class and its methods, and calls one by its name.
- changed: The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, <ins>outside an app's statics and singletons,</ins> and answers PHP's `gc_` functions. `any` makes a collection that goes into a `mixed` the array PHP reads it as. `any` puts a collection into a `mixed`: a `List` as the array PHP reads it as, a `Map` and a `Set` as themselves. `builtin` holds PHP's functions as compiled code calls them.
- unchanged: What a native test program says to `sharp test`, in `tests`: the tests of its share, then what each one threw.
- unchanged: The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `run_replaceable` serves it from a worker process, so the app's file can be replaced while it serves.
- changed: A native web program links `web`, which holds the library, the server and the interpreter, and calls `sharp_serve` with the function that answers a request. What PHP writes while a request is answered is in its response, and a `Console` line or a warning goes to standard output. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`. <ins>One app per process and compile holds the statics and singletons, which the requests of every thread share.</ins>

### Depends on

Unchanged.

## Related work

Decisions: none.
Designs: `docs/architecture/slices/32-hosts.md`.
Other projects: none.

## Overlaps

none

## Verification

In `sharp/bin/native-program`:

- A page that fills a static `Map` once answers from it on its second request, on another thread, with no second fill.
- 64 requests on 8 threads each run `Web.hits += 1`, and the count is 64.
- A singleton built at start is the same object on every thread.
- `sharp check` gives UX's error for a static `RuleSet`, a `singleton` of one and a static's `via` of one, and none for a value, a `readonly` object or a `synchronized` one.
- A static's `via` behavior that reads the same static ends, with no deadlock.
- A class no request uses runs no initial value.
- A new compile runs each initial value again.

## Done when

- Verification passes on the Mac test host and on Linux.
- The 1-row DbContext page drops by `mappingOf`'s cost, counted with callgrind.
- TechEmpower plaintext's instructions and processor seconds a request stand beside today's.

## Revisions

- 9: the uniqueness test loads with `Acquire`, a static with storage reads under a shared read lock that never covers user code, and every static starts on first use, from php# Neon's review.
- 8: one app per process, as ASP.NET Core's host runs it, with atomic counts and Swift 6's `Sendable` for app state. Refused in 7: an app per thread broke `SharedMap` and `singleton`, and PHP# lost static writes and `via` on statics.
- 6, 7: an app per thread, copied from uWebSockets.
- 5: an app per thread, copied from actix-web.
- 1 to 4: a worker each request held, copied from FrankenPHP.
