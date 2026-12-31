# Compact string header, typed packed Map/Set entries, and O(1) List head ops

## Request
> explore the best ideas from those worktrees & see how can we can graft the best parts to php#; open up new tickets, shape them, design them, and help orchestrate them. Get those speed improvements in our main engine.
(2026-12-31)

- "graft the best parts to php#": port `origin/goal-b`'s core runtime data-structure commits (`4611b15149a`, `e6bb2fe49f2`, `a33709d10a3`, `35155730239`, `5cabf5e91d1`, `ef380139350`, `cfa1d0eac7a`, `839d862c96c`, `685154d9023`) into `sharp/runtime` and `sharp/mago/crates/native`.
- "improve ram, cpu, total instruction count": cut per-string, per-map, and per-list memory overhead and eliminate O(n) shifts on `List` head operations.

## Related requests
- Command-line CPU, instructions, and peak RSS are tracked by `benchmark/cli.sh` and `sharp-perf collect cli` (`benchmark/sharp-perf/src/collector/cli.rs`).

## Problem
Core runtime value layouts currently pay heavy per-object memory and indirection costs:
1. Each `string` uses two allocations or an oversized header (16 bytes larger than necessary), copies on every byte appended for short strings up to 1 KiB, and allocates 8-byte references per character for `text.characters()`.
2. Each `Map` and `Set` stores 32-byte generic entries, boxes small struct keys and values on the heap, allocates hash chains in a separate block, and starts with capacity 8 (36 MB vs 20 MB on a tree of 200,000 small maps).
3. `List` head operations (`take(0)` and `insert(0, x)`) shift all remaining elements in O(n) time.

## Why
Compacting `string`, `Map`, `Set`, and `List` cuts heap memory across almost every PHP# program (strings -16 B each; 60k-row table 11.0 MB to 9.5 MB; 200k small maps 36 MB to 20 MB) and turns queue/deque patterns on `List` from O(n) to O(1).

## Goal
Beat Rust on CPU time, peak RAM, and total instruction count in native PHP# programs.

## Current state
On `origin/master`, `sharp/runtime/src/value.rs` holds all string, list, map, and set layouts in one file with separate string/map buffers, boxed map entries, and O(n) `List` head shifts.

## Root cause
Initial native value representations prioritized uniform generic slots over compact single-allocation layouts and typed entry storage.

## Solution
Port nine clean `origin/goal-b` commits onto `origin/master`:
1. `4611b15149a` + `e6bb2fe49f2` + `a33709d10a3` + `35155730239`: Move string layout into a dedicated `text.rs` module under `sharp/runtime/src/value/` with a single-allocation inline buffer, a 1-word length/flags/lazy-hash header (16 bytes smaller per string), in-place growth for short strings up to 1 KiB, singletons for ASCII bytes, and a compact `text.characters()` view.
2. `5cabf5e91d1` + `ef380139350` + `cfa1d0eac7a`: Store `Map` and `Set` entries in typed packed layouts (new `packed.rs` under `sharp/runtime/src/value/`) holding small structs inline as fields, store hash chains behind entries in one allocation, start capacity at 2 instead of 8 (200k maps: 36 MB to 20 MB), and pace cycle collection by retained memory.
3. `839d862c96c` + `685154d9023`: Track a leading `skipped` count on `List` so `take(0)` and `insert(0, x)` run in O(1) without ring-buffer indirection.

## Ways
| Requirement / Capability | CURRENT | Port goal-b text/packed/skipped commits | Generic 32-byte slots + ring buffer |
| --- | --- | --- | --- |
| Single-object string, -16 B/string, in-place short growth | no | yes | no |
| Typed packed Map/Set entries + single block (36 MB -> 20 MB) | no | yes | no |
| O(1) List head take/insert with contiguous slice indexing | no | yes | no |
| Preserve PHP# value and mixed/array interop | yes | yes | yes |

`CURRENT` pays 16 extra bytes per string, 2 allocations per map, and O(n) head shifts. A ring buffer breaks contiguous slice indexing for SIMD/memcpy fast paths.

## User's perspective
String-heavy, map-heavy, and queue-heavy PHP# programs use substantially less RAM (15 to 45 percent less on tables and map trees) and run faster with zero code changes.

## UX
None. Internal runtime data-structure optimization only.

## Architecture
Before:
```
string -> oversized header / separate byte buffer; copies on short append
Map/Set -> 2 allocations (entries + chains), capacity 8, 32 B generic slots, boxed struct keys/values
List -> O(n) memmove on take(0) and insert(0)
```

After:
```
value/text.rs   -> 1-object string, 1-word len/flags/hash header (-16 B), in-place <=1 KiB growth, ASCII singletons
value/packed.rs -> 1-block Map/Set (entries + trailing chains), start cap 2, typed inline struct keys/values
List            -> contiguous buffer with leading `skipped` offset for O(1) head take/insert
```

Boundary rule: `sharp-runtime` owns the `value/text.rs`, `value/packed.rs`, and `List` memory layouts and lookup kernels; `mago-native` emits typed entry reads/writes and lowers `characters()` views.

Answers to the five architecture questions:
1. Precedent: follows Swift's compact native string and specialized collection storage (`sharp/runtime/Precedent.md`).
2. Module precedent holds for `sharp/runtime`.
3. First principles: store bytes inline behind a 1-word header, store map entries at their exact typed width with chains in the same allocation, and track a head offset for O(1) list front ops.
4. Current architecture supports this directly inside `sharp/runtime/src/value/` and `mago-native` with no workarounds.
5. Public API of `sharp-runtime` is unchanged.

Files added or modified:
- `sharp/runtime/src/value/`: add `text.rs`, `packed.rs`; modify `value.rs`, `string.rs`, `cycles.rs`, `any.rs`
- `sharp/mago/crates/native/src/`: modify `llvm.rs`, `llvm/entries.rs`, `llvm/lists.rs`, `llvm/texts.rs`, `front.rs`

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
Designs: `docs/designs/liveness-release-and-in-place-mutation/design.md` (preceding engine graft).
Other projects: none.

## Overlaps
none

## Verification
- Full runtime and native compiler test suites pass (covering strings, UTF-8/ASCII flags, `characters()`, packed maps/sets with struct keys/values, `mixed` interop, cycle collection, and `List` head ops): `cargo test --manifest-path sharp/runtime/Cargo.toml` and `cargo test --manifest-path sharp/mago/Cargo.toml -p mago-native`.
- `SPEED_CLI` scenario (`sharp-perf collect cli`, `benchmark/sharp-perf/src/collector/cli.rs`, bar `1.0005` with `10_000` instruction floor): `words` instructions and peak RSS drop strictly below `origin/master` (`goal-b` cut 60k-row string tables `11.0 MB -> 9.5 MB` and 200k small maps `36 MB -> 20 MB`).
- `SPEED` scenario (`benchmark/speed.php`, bar `INSTRUCTION_GROWTH = 1.001` / `FAILING_GROWTH = 1.01` / `MEMORY_GROWTH = 1.029`): no compiler regression.

## Done when
- All nine `origin/goal-b` commits (`4611b15149a`, `e6bb2fe49f2`, `a33709d10a3`, `35155730239`, `5cabf5e91d1`, `ef380139350`, `cfa1d0eac7a`, `839d862c96c`, `685154d9023`) are ported cleanly onto `origin/master`.
- All runtime and native tests pass.
- `sharp-perf collect cli` shows lower instructions and peak RSS than `origin/master`.

## Revisions
- rev 1: Initial design porting `origin/goal-b` compact string, packed Map/Set, and O(1) List head commits.
