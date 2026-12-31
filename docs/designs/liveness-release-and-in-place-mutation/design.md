# Native compiler releases locals at last read and mutates unique values in place

## Request
> explore the best ideas from those worktrees & see how can we can graft the best parts to php#; open up new tickets, shape them, design them, and help orchestrate them. Get those speed improvements in our main engine.
(2026-12-31)

- "graft the best parts to php#": port `origin/goal-b`'s liveness analysis, loop-turn release, and functional-but-in-place (FBIP) mutation commits (`9ff164cc39d`, `846629ed277`, `5bc2a0fa9d6`, `06c7a05a138`, `b1934453eaf`, `de1f397d141`, `f9536031d13`, `0aca7993759`) into `sharp/mago/crates/native` and `sharp/runtime`.
- "improve ram, cpu, total instruction count": eliminate reference-count bumps on last reads, release dead values immediately instead of at function exit, and mutate uniquely owned lists, maps, fields, and strings in place without copy-on-write copies.

## Related requests
- Command-line CPU, instructions, and peak RSS are tracked by `benchmark/cli.sh` and `sharp-perf collect cli` (`benchmark/sharp-perf/src/collector/cli.rs`).

## Problem
Without liveness-driven last-use moves and FBIP mutation, native PHP# programs pay two compounding costs:
1. Locals and loop-iterated elements stay alive until scope exit (`for (const line of this.lines())` retains every line in memory alongside everything built from them), inflating peak RSS and keeping reference counts > 1.
2. Because reference counts stay > 1 until return, reading a list, map, or text from a local, argument, field, or container, modifying it, and writing it back triggers an O(n) copy-on-write clone on every step (10,000 updates to one list took 1,301 ms instead of 1.8 ms on `goal-b`).

## Why
Liveness-based last-use moves, loop-turn drops, and in-place mutation turn O(n^2) container update loops into O(n) in-place updates (1,301 ms to 1.8 ms), cut streaming-loop peak memory dramatically, and serve as the foundation for flat unboxed structs and list-chain fusion.

## Goal
Beat Rust on CPU time, peak RAM, and total instruction count in native PHP# programs.

## Current state
On `origin/master`, `sharp/mago/crates/native/src/llvm.rs` releases locals at scope end and increments reference counts on reads without backward liveness analysis, loop-turn drops, or take-and-put-back in-place field/container updates.

## Root cause
Code generation lowered every local read as a retain and every release at function exit, leaving unique values with refcount >= 2 at mutation sites.

## Solution
Port eight clean `origin/goal-b` commits onto `origin/master` (excluding the benchmark-only files in `f9536031d13`):
1. `9ff164cc39d` + `846629ed277` + `5bc2a0fa9d6`: Add backward liveness analysis (new `ends.rs` under `sharp/mago/crates/native/src/llvm/`) that drops each local immediately after its last read, converts last reads (including nullable locals) into moves with zero retain/release, and collects cycles by header bits (`sharp/runtime/src/cycles.rs`, `value.rs`).
2. `06c7a05a138`: Add loop-turn element drop (new `spent.rs` under `sharp/mago/crates/native/src/`) so `for (const x of list)` releases each element when its iteration ends (when no destructor/effect observes it).
3. `b1934453eaf` + `de1f397d141` + `f9536031d13` + `0aca7993759`: Enable FBIP in-place mutation for caller-dead arguments, field read-modify-write (new `take.rs` under `sharp/mago/crates/native/src/`), and map/list/text read-modify-write (`llvm/entries.rs`, `llvm/lists.rs`, `llvm/texts.rs`, `value.rs`).

## Ways
| Requirement / Capability | CURRENT | Port goal-b liveness + spent + FBIP | Runtime CoW without liveness |
| --- | --- | --- | --- |
| Release locals at last read and move without retain | no | yes | no |
| Drop iterated list elements each loop turn | no | yes | no |
| Mutate unique lists/maps/fields/texts in place (1,301 ms -> 1.8 ms) | no | yes | no |
| Preserve PHP# value semantics and destructor order | yes | yes | yes |

`CURRENT` and runtime-only CoW keep refcounts >= 2 across reads, forcing O(n) copies and holding loop memory until exit.

## User's perspective
Loops over large inputs use much less peak RAM, and updating lists, maps, fields, and strings in place runs orders of magnitude faster (10,000 list-in-map updates drop from 1,301 ms to 1.8 ms) with no language or code changes.

## UX
None. Internal compiler and runtime optimization only.

## Architecture
Before:
```
MIR -> llvm.rs emits retain on every read, release at scope exit
    -> refcount >= 2 at mutation sites -> O(n) CoW copy
    -> loop elements held until loop finishes
```

After:
```
MIR -> llvm/ends.rs backward liveness -> move at last read, drop immediately after
    -> spent.rs -> release iterated elements at end of each loop turn
    -> take.rs + entries/lists/texts -> take out of field/map/list, mutate in place, put back
    -> runtime cycles.rs collects cycles by header bits
```

Boundary rule: `mago-native` proves liveness, last-use moves, loop-turn safety, and take/put-back legality at compile time; `sharp-runtime` executes fast unique-refcount in-place mutations and header-bit cycle collection.

Answers to the five architecture questions:
1. Precedent: follows Swift's ARC last-use move and CoW uniqueness model (`sharp/runtime/Precedent.md`) and Koka/Lean FBIP.
2. Module precedent holds for `sharp/runtime`.
3. First principles: a value's lifetime ends at its last read, and a uniquely owned container does not need a copy to mutate.
4. Current architecture supports this directly in `mago-native` and `sharp-runtime` with no workarounds (reconciling cleanly with `origin/master`'s refactored `llvm.rs`).
5. Public API of `sharp-runtime` is unchanged.

Files added or modified:
- `sharp/mago/crates/native/src/`: add `llvm/ends.rs`, `spent.rs`, `take.rs`; modify `lib.rs`, `mir.rs`, `front.rs`, `llvm.rs`, `llvm/coroutine.rs`, `llvm/entries.rs`, `llvm/lists.rs`, `llvm/texts.rs`, `llvm/memory.rs`, `walk.rs`
- `sharp/runtime/src/`: modify `cycles.rs`, `value.rs`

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
Designs: `docs/designs/link-only-called-library-and-target-bitcode/design.md` (preceding engine graft).
Other projects: none.

## Overlaps
none

## Verification
- Native compiler, runtime, and cycle-collector tests pass (including destructor-order, aliasing, exception-unwinding, and CoW mutation tests): `cargo test --manifest-path sharp/runtime/Cargo.toml` and `cargo test --manifest-path sharp/mago/Cargo.toml -p mago-native`.
- `SPEED_CLI` scenario (`sharp-perf collect cli`, `benchmark/sharp-perf/src/collector/cli.rs`, bar `1.0005` with `10_000` instruction floor): `words` instructions and peak RSS drop strictly below `origin/master` (`goal-b` cut 10,000 list-in-map updates from 1,301 ms to 1.8 ms).
- `SPEED` scenario (`benchmark/speed.php`, bar `INSTRUCTION_GROWTH = 1.001` / `FAILING_GROWTH = 1.01` / `MEMORY_GROWTH = 1.029`): no compiler regression.

## Done when
- All eight `origin/goal-b` liveness, loop-turn drop, and FBIP commits (`9ff164cc39d`, `846629ed277`, `5bc2a0fa9d6`, `06c7a05a138`, `b1934453eaf`, `de1f397d141`, `f9536031d13`, `0aca7993759`) are ported cleanly onto `origin/master`.
- All native and runtime tests pass with zero leaks or aliasing bugs.
- `sharp-perf collect cli` confirms lower instructions and peak RSS than `origin/master`.

## Revisions
- rev 1: Initial design porting `origin/goal-b` liveness (`ends.rs`), loop-turn drop (`spent.rs`), and FBIP (`take.rs`) commits.
