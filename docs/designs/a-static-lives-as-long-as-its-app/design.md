# One app serves every request of a native web server

## Request

> okay, that seems like a better shape (12-29)

The shape is php# Neon's: one process runs one `App`, as ASP.NET Core does, a request's own state lives in `scoped` services, and static writes and `via` stay. The host is A1, static writes A3, `via` A4.

> we want to solve stuff we can prove, not absurd edge cases. I want a clean architecture here. (12-29)

Each part ends a cost or a fault measured or read in the code. No `SharedMap` or `ConcurrentMap` comes: a static's own lock and a `synchronized` class give shared state its one way.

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

The native server took php-http's worker model, PHP's ZTS: each worker thread runs its own PHP context, so the app became one per thread (spec line 930: "A host that runs several workers runs one app in each"). `$SHARP_LOOP/precedents.md` names ASP.NET Core's host for the app's lifetime, which builds the container once per process. The runtime's values were built for one thread (`holders: Cell<i64>`, `sharp/runtime/src/value.rs`), though `sharp/runtime/Precedent.md` names Swift's runtime, whose counts are atomic.

## Solution

The native server runs one app per process and compile, as ASP.NET Core's host does: it builds the statics and singletons once, and every worker thread serves from them. Values count atomically, as Swift's do. What app state holds follows Swift 6's `Sendable`: a value, a `readonly` object or a `synchronized` object. A static's write takes that static's own lock.

## Ways

| Wanted | CURRENT | A: one app, atomic counts | B: one app, counts atomic once shared | C: one app per thread |
| --- | --- | --- | --- | --- |
| A static cache lasts across requests and threads | no | yes | yes | no |
| A singleton is one per app | no | yes | yes | no |
| Static writes and `via` stay | yes | yes | yes | no |
| No data race compiles | yes | yes | yes | yes |
| A request costs at most 3% more instructions than today | yes | yes | no | yes |

C was revision 7, which the language owner refused. B copies CPython 3.13's biased counting beside Swift's runtime, a second precedent, so it wins only if A's atomic counts cost a request more than B's flag. Spike S1 in `shaping.md` measured 2.5% to 3.0% more instructions for A and 3.7% for B, so A wins.

## User's perspective

A developer keeps a cache in a static or a singleton, and the app builds it once. A static that holds a plain changeable object, an `Any?`, a `List<Any>` or a plain interface is a compile error that says what to hold instead. Plain PHP files keep PHP's rules.

## UX

```text
$ sharp check
error: `Prices.rules` holds a `RuleSet`, which every thread of the app shares,
       and a `RuleSet` can be changed
  --> app/Prices.sharp:4:5
help: Hold a value, or make `RuleSet` synchronized.
```

The help offers no `readonly RuleSet`, since a static property can't be written `readonly`.

```text
$ sharp check
error: `Prices.extra` holds an `Any?` or an `object`, which every thread of the app
       shares, and what it holds can be changed.
help: Hold a value of a type that says what it is.
```

A static typed `List<Any>` gets the same error, and one typed with a plain interface names that interface.

The first error also names a `singleton` of such a class, and a static's `via` behavior of one. `Web.hits += 1;` compiles, and two threads never lose an increment. Spec line 930 says "Under the native server one app serves every thread of the process" in place of "A host that runs several workers runs one app in each", line 9963 "The app builds its singletons once, before the server takes a request", and line 9670 loses its sentence on singletons per thread.

## Architecture

```mermaid
flowchart TB
  server["server: one generation per compile"] -->|builds once| app["app: statics and singletons"]
  server -->|N threads| worker["worker thread: event loop, requests, scoped services"]
  worker -->|reads| app
```

- A1 `Generation::start` builds the app once, its singletons included, before its threads take a request. A thread's `start` sets up only that thread. A new compile builds a new app, and the old one ends with its last request.
- A2 `holders` becomes an `AtomicI64`, counted as `swift_retain` and `swift_release` count, and the uniqueness test loads with `Acquire`. A value that is never freed is never counted. [runtime.md](runtime.md) holds each place that changes.
- A3 Every static runs its initial value on first use, as `docs/spec.md` line 925 says. A class's statics whose initial value throws run nothing again, as the spec says, and the retry below is for a `lazy` property. A `lazy` property of an object is computed under the same claim as a `static lazy`. The ready value lives in a `OnceLock` (or `OnceLock<RwLock<...>>` for a mutable static), while user initialization runs outside `OnceLock`'s blocking closure under call-chain ownership in the generation's wait graph: success publishes once and wakes waiters; failure propagates, clears ownership, and lets the next reader retry. [runtime.md](runtime.md) holds the rules.
- A4 The analyzer in `sharp/mago` refuses a static, a `singleton` and a static's `via` behavior whose type isn't shareable: a value type, a `readonly` object of shareable fields, or a `synchronized` object, with UX's error. A test module's singletons and a type parameter's values are not judged. A test program's singleton or static that counts is `synchronized`. Its API stays as it is.
- A5 A `synchronized` object is owned by the call chain (preserving `docs/spec.md` section 34 and `sharp_async.c` lines 710 to 745 across workers): an awaited nested call in the same chain re-enters and increments depth, each `Async.parallel` branch has its own chain, and independent callers suspend and queue until outermost exit even on the same thread. A3 and A5 share one wait graph per generation, throwing `DeadlockError` naming the participants whenever a wait would close a cycle.
- A6 Object handles take their numbers from one counter per process, and the cycle collector leaves app state alone, which lives until its count ends or its app does. A cycle let go inside app state is never collected. Compiled code marks what it writes into app state, and the collector neither lists nor traces a marked object.
- A7 In the library, `EntityModel.built` and `DbContext.models` hold readonly models, the antiforgery token is kept on the request's `HttpContext`, and `MetadataCache` and the extension host classes, which hold objects that change, become `synchronized`.
- A8 `per_request`, `COPIED`, `Copied` and `statics::forget` go. Plain PHP statics stay per request, under PHP's rules.
- A9 A database stays one `singleton` object, and each thread takes a connection of its own for it, with that connection's turn, as .NET's pooled data source hands each caller a connection. Statements of two threads never wait on each other.

1. Each part copies one precedent: ASP.NET Core's host, Swift's runtime and `Sendable`, and Orleans for `synchronized`.
2. Each Module's Precedent holds, and the runtime now copies Swift's whole.
3. One app per process holds each static and singleton once, and a request holds only its scope.
4. The app per thread worked around the host's precedent, and A1 changes it.
5. A developer writes a static, a singleton and a `synchronized` class as before.

### Breadboard

none

## The compiler, `sharp/mago`

### Capabilities

- changed: A PHP# developer can trust that a program that builds holds no mistake the compiler knows of. <ins>A static or a singleton that two requests could change at once is one, so one typed `Any?`, `List<Any>`, a plain interface or a class that changes no longer compiles.</ins>

### Precedent

Unchanged.

### API

Unchanged.

### Depends on

Unchanged.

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

One case is open: a static's `via` behavior reading its own static can't run, since the native compiler compiles no property behavior yet.

- A page that fills a static `Map` once answers from it on its second request, on another thread, with no second fill.
- 64 requests on 8 threads each run `Web.hits += 1`, and the count is 64.
- A singleton built at start is the same object on every thread.
- A web app with a `singleton` database answers 2,000 requests, 64 at once, each on its thread's own connection.
- `sharp check` gives UX's error for a static `RuleSet`, a `singleton` of one and a static's `via` of one, and none for a value, a `readonly` object or a `synchronized` one.
- A static's `via` behavior that reads the same static ends, with no deadlock. (open)
- A cycle let go in app state is not collected, and requests that first read a shared object's `lazy` property together compute it once.
- A class no request uses runs no initial value.
- A new compile runs each initial value again.
- Call-chain ownership and wait-graph checks (across workers and on one worker): nested re-entry on a `synchronized` object, independent caller queuing on the same thread, self-read of an unfinished static, two-initializer `A`/`B` cycle, mixed static and `synchronized` cycle (each throwing `DeadlockError` naming the participants), and retry after a throwing lazy initializer.

## Done when

- Verification passes on the Mac test host and on Linux.
- The 1-row DbContext page drops by `mappingOf`'s cost, counted with callgrind.
- TechEmpower plaintext's instructions and processor seconds a request stand beside today's.

## Revisions

- 13: A9, each thread takes its own connection to a `singleton` database, with its Verification line.
- 12: the build's differences: more static types are refused, the help offers no `readonly`, a class's statics never run again, the antiforgery token is on `HttpContext`, the extension host classes are `synchronized`, and test modules and type parameters are not judged.
- 11: A3 runs user initialization outside `OnceLock`'s blocking closure with retry on failure, A5 tracks `synchronized` ownership by call chain across workers, and both share one wait graph per generation throwing `DeadlockError` on cycles, from php# Astra's settlement and php# Neon's finalization.
- 10: S1 picked A, and a value never freed is never counted.
- 9: the uniqueness test loads with `Acquire`, a static with storage reads under a shared read lock that never covers user code, and every static starts on first use, from php# Neon's review.
- 8: one app per process, as ASP.NET Core's host runs it, with atomic counts and Swift 6's `Sendable` for app state.
- 1 to 7: a worker per request, then an app per thread, which the language owner refused.
