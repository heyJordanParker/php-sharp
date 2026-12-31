# Compact Decimal, Date, and SortedMap with fast parsing and SIMD hot paths

## Request
> explore the best ideas from those worktrees & see how can we can graft the best parts to php#; open up new tickets, shape them, design them, and help orchestrate them. Get those speed improvements in our main engine.
(2026-12-31)

- "graft the best parts to php#": port `origin/goal-b` standard library and runtime hot-path commits (`dc88dc89478`, `334176c2d1f`, `8f215bd9732`, `0a16b4a7a5d`, `d71102e160e`, `705d377df17`, `b384e69c466`, `76d92e4bba7`, and the URL parser part of `9cd196a8577`) into `sharp/composer/library/Sharp/`, `sharp/runtime/`, and `sharp/mago/crates/native/`.
- "minor standard library changes are fine for you to own": all changes are internal data-structure, parser, and runtime-helper optimizations; no public PHP# types, method signatures, or specimen syntax change.

## Related requests
- CLI execution cost and memory are tracked by `benchmark/cli.sh` and `sharp-perf collect cli` (`benchmark/sharp-perf/src/collector/cli.rs`).

## Problem
Hot standard-library types and runtime primitives currently perform avoidable allocations, repeated scans, and O(n) shifts:
1. `Decimal` and `BigInteger` shell through `bcmath` string formatting/parsing on every arithmetic op even for numbers up to 37 digits.
2. `Date` stores multiple fields instead of a single packed integer, costing 37 MB instead of 17 MB for 510,000 bank entries and multi-field comparisons.
3. `SortedMap` and `SortedSet` shift all trailing keys on every insert/remove and look up keys two or three times per read.
4. `Int`, `Float`, and `Decimal` parsing validate and parse digits in multiple passes.
5. `List<int>` search scans one element at a time instead of SIMD (8+ ints/step), and string ordering calls into a helper instead of comparing the first 8 bytes big-endian inline.
6. `RoutePath` re-parses `{id}` segments, constraints, and field types on every request, and `url.rs` allocates intermediate `Vec<u8>` parts (`750 ns` vs `90 ns` in-place).

## Why
These are self-contained, high-impact CPU and RAM wins across everyday PHP# applications (finance/dates, sorted collections, parsing, routing, text/list scanning) with zero public API changes.

## Goal
Beat Rust on CPU time, peak RAM, and total instruction count across PHP# standard-library workloads.

## Current state
On `origin/master`, `Decimal.sharp`, `BigInteger.sharp`, `Date.sharp`, `SortedMap.sharp`, `SortedSet.sharp`, `Float.sharp`, and `RoutePath.sharp` have zero drift from the common base (`3f5d01283fca`). `Int.sharp`, `builtin.rs`, `string.rs`, and `url.rs` have minor drift that the builder reconciles cleanly while porting.

## Root cause
Standard-library types and runtime helpers were first implemented for correctness over boxed strings, flat arrays, and scalar loops without fast paths for common sizes.

## Solution
Port nine clean `origin/goal-b` commits onto `origin/master` (skipping benchmark-only additions in `dc88dc89478`):
1. `dc88dc89478` + `334176c2d1f`: Fast 1-integer (`i128`) arithmetic for `Decimal` and `BigInteger` up to 37 digits (new `decimal.rs` in `sharp/runtime/src/`, plus `Decimal.sharp`, `BigInteger.sharp`, `Date.plusDays` same-month fast path) and single-pass decimal parsing/validation.
2. `8f215bd9732`: Pack `Date` into one integer (`sharp/composer/library/Sharp/Time/Date.sharp`), cutting 510,000 entries from 37 MB to 17 MB and making comparisons one integer op.
3. `0a16b4a7a5d`: Store `SortedMap` and `SortedSet` keys in 256-key blocks (new `Internal/Blocks.sharp` and `Internal/SortedKeys.sharp`) and reduce reads to a single lookup.
4. `d71102e160e`: Single-pass `Int` and `Float` digit parsing in `sharp/runtime/src/builtin.rs`, `Int.sharp`, and `Float.sharp`.
5. `705d377df17` + `b384e69c466`: Vectorized `List<int>` lookup (AVX2 on x86-64 with scalar/arm64 fallback) and 8-byte big-endian text comparison without a function call.
6. `76d92e4bba7` + URL parser part of `9cd196a8577`: Pre-compile `RoutePath` segments once in the constructor (new `RouteSegment.sharp` and `RouteValue.sharp`, cutting 1/3 off `/orders/{id}`) and parse URLs in-place via `url::places()` (`750 ns` to `90 ns`).

## Ways
| Requirement / Capability | CURRENT | Port goal-b stdlib & SIMD commits | Keep bcmath / flat SortedMap / scalar loops |
| --- | --- | --- | --- |
| <=37-digit Decimal/BigInteger without bcmath | no | yes | no |
| 1-int Date (37 MB -> 17 MB / 510k entries) | no | yes | no |
| Blocked SortedMap/SortedSet (256-key blocks, 1 lookup) | no | yes | no |
| Single-pass Int/Float/Decimal parse + SIMD int search + 8-byte text cmp | no | yes | no |
| Pre-compiled RoutePath + 90 ns in-place URL parse | no | yes | no |
| Zero public API or specimen changes | yes | yes | yes |

`CURRENT` leaves all six hot paths allocating, re-parsing, or scanning scalarly.

## User's perspective
Existing PHP# code using `Decimal`, `BigInteger`, `Date`, `SortedMap`, `SortedSet`, `Int`, `Float`, `List<int>`, `string`, `Url`, and `RoutePath` runs faster and uses less RAM with no code changes.

## UX
None. Internal standard library and runtime optimization only.

## Architecture
Before:
```
Decimal/BigInteger -> bcmath string round-trip per op
Date               -> multi-field object (37 MB / 510k)
SortedMap/Set      -> flat list O(n) shift + 2-3 lookups/read
Int/Float/Decimal  -> multi-pass validation & parse
List<int>/string   -> scalar search / function-call compare
RoutePath / Url    -> per-request pattern split / Vec<u8> URL parts
```

After:
```
Decimal/BigInteger -> i128 fast path (<=37 digits) in runtime decimal.rs, bcmath fallback
Date               -> single packed integer (17 MB / 510k)
SortedMap/Set      -> 256-key Internal.Blocks<T> + single lookup
Int/Float/Decimal  -> single-pass runtime parsers
List<int>/string   -> AVX2 (with portable fallback) int search + 8-byte BE prefix compare
RoutePath / Url    -> constructor-compiled RouteSegment + zero-alloc url::places()
```

Boundary rule: pure PHP# data structures (`Date`, `SortedMap`, `SortedSet`, `RoutePath`) live in `sharp/composer/library/Sharp/`; low-level numeric, SIMD, text, and URL kernels live in `sharp/runtime/src/`; `mago-native` lowers the intrinsics.

Answers to the five architecture questions:
1. Precedent: preserves Swift-runtime native helpers (`sharp/runtime/Precedent.md`) and PHP#'s standard library APIs.
2. Module precedent holds for `sharp/runtime`.
3. First principles: fixed-width values (`Date`, small `Decimal`), B-tree-style blocks (`SortedMap`), single-pass parsing, and constructor-time route compilation store each fact once in its compact representation.
4. Current architecture supports every change directly with no workarounds.
5. Public API of `sharp-runtime` and `Sharp.*` is unchanged.

Files added or modified:
- `sharp/composer/library/Sharp/`: add `Internal/Blocks.sharp`, `Internal/SortedKeys.sharp`, `Net/RouteSegment.sharp`, `Net/RouteValue.sharp`; modify `Decimal.sharp`, `BigInteger.sharp`, `Time/Date.sharp`, `Int.sharp`, `Float.sharp`, `Collections/SortedMap.sharp`, `Collections/SortedSet.sharp`, `Net/RoutePath.sharp`, `Net/Url.sharp`
- `sharp/runtime/src/`: add `decimal.rs`; modify `lib.rs`, `builtin.rs`, `math.rs`, `string.rs`, `url.rs` (plus `tests/builtin.rs`, `tests/url.rs`)
- `sharp/mago/crates/native/src/`: modify `front.rs`, `llvm.rs`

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
Designs: `docs/designs/speed-request-noise-floor/design.md` (sets `SPEED_CLI` and `SPEED_REQUEST` comparison bars).
Other projects: none.

## Overlaps
none

## Verification
- Runtime and library tests pass on both x86-64 and arm64 (verifying AVX2 fallback): `cargo test --manifest-path sharp/runtime/Cargo.toml` and `sharp test` on `sharp/composer/library` (including `Decimal`, `BigInteger`, `Date`, `SortedMap`, `SortedSet`, `Int`, `Float`, `RoutePath`, `Url`).
- `SPEED_CLI` scenario (`sharp-perf collect cli`, `benchmark/sharp-perf/src/collector/cli.rs`, bar `1.0005` with `10_000` instruction floor): `words` instructions drop below `origin/master`; `goal-b` measured `Date` 510k entries `37 MB -> 17 MB`, `Url` `750 ns -> 90 ns`, `/orders/{id}` `-33%`.
- `SPEED` scenario (`benchmark/speed.php`, bar `INSTRUCTION_GROWTH = 1.001` / `FAILING_GROWTH = 1.01` / `MEMORY_GROWTH = 1.029`): no compiler regression.

## Done when
- All nine `origin/goal-b` commits (`dc88dc89478`, `334176c2d1f`, `8f215bd9732`, `0a16b4a7a5d`, `d71102e160e`, `705d377df17`, `b384e69c466`, `76d92e4bba7`, URL parser part of `9cd196a8577`) are ported cleanly onto `origin/master`.
- All runtime, native, and standard library tests pass on both x86-64 and arm64.
- `sharp-perf collect cli` and microbenchmarks confirm lower instructions and memory than `origin/master`.

## Revisions
- rev 1: Initial design porting `origin/goal-b` compact stdlib, fast parsing, routing/URL, and SIMD hot-path commits.
