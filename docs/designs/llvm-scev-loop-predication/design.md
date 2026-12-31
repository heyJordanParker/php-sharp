# Add LLVM SCEV loop predication pass to hoist bounds and overflow checks

## Request
> explore the best ideas from those worktrees & see how can we can graft the best parts to php#; open up new tickets, shape them, design them, and help orchestrate them. Get those speed improvements in our main engine.
(2026-12-31)

- "graft the best parts to php#": port `origin/goal-b`'s LLVM loop predication and counted-loop list pre-sizing commits (`9ad7e1358a3`, `73af4b38320`) into `sharp/mago/crates/native`.
- "improve ram, cpu, total instruction count": hoist bounds and integer-overflow checks out of counted loops so LLVM auto-vectorizes tight numeric and list-filling loops, while keeping an exact checked fallback loop whenever a precondition fails.

## Related requests
- Command-line CPU, instructions, and peak RSS are tracked by `benchmark/cli.sh` and `sharp-perf collect cli` (`benchmark/sharp-perf/src/collector/cli.rs`).

## Problem
Counted loops in native PHP# programs currently keep per-iteration list bounds checks, integer overflow checks, and list capacity-growth checks inside the loop body. Those side-exit branches block LLVM's loop vectorizer and add branch instructions on every iteration even when ScalarEvolution (SCEV) can prove the loop's min/max index and arithmetic range upfront.

## Why
Hoisting proven bounds/overflow guards above the loop (with a checked fallback loop if the guard fails) and pre-sizing lists filled by counted loops lets LLVM auto-vectorize numeric and array-heavy loops without weakening PHP#'s exact overflow or out-of-bounds semantics.

## Goal
Beat Rust on CPU time, peak RAM, and total instruction count in native PHP# programs.

## Current state
On `origin/master`, `sharp/mago/crates/native` runs LLVM's standard optimization pipeline without a custom SCEV loop-predication pass or counted-loop list pre-sizing.

## Root cause
LLVM's default pipeline does not predicate PHP#'s runtime-exception bounds/overflow exits or pre-reserve `List` capacity for counted loops.

## Solution
Port two clean `origin/goal-b` commits onto `origin/master` (after `bitcode.cpp` lands in `docs/designs/link-only-called-library-and-target-bitcode/design.md`):
1. `9ad7e1358a3`: Add an LLVM ScalarEvolution loop-predication pass (new `loops.cpp` under `sharp/mago/crates/native/src/`, wired through `bitcode.cpp` and `build.rs`) that versions counted loops into a check-free fast loop (guarded by hoisted range/overflow checks) and the original checked fallback loop.
2. `73af4b38320`: Pre-size `List` capacity before counted loops that append one element per iteration, eliminating repeated reallocations and growth checks inside the loop.

## Ways
| Requirement / Capability | CURRENT | Port goal-b loops.cpp + list pre-sizing | Unsafe unchecked loops |
| --- | --- | --- | --- |
| Hoist bounds/overflow checks for LLVM vectorization | no | yes | yes |
| Pre-size lists filled by counted loops | no | yes | no |
| Preserve exact overflow and bounds-error semantics | yes | yes | no |

`CURRENT` blocks LLVM auto-vectorization on counted loops. Unchecked loops violate PHP#'s safety guarantees.

## User's perspective
Tight counted loops over numbers and lists run faster and allocate once instead of growing repeatedly, with identical overflow and out-of-bounds behavior.

## UX
None. Internal LLVM optimization pass only.

## Architecture
Before:
```
LLVM IR counted loop -> per-iteration bounds/overflow/grow checks -> scalar loop only
```

After:
```
LLVM IR counted loop -> loops.cpp (SCEV range check + list pre-size)
                     -> if guard holds: check-free fast loop (LLVM auto-vectorizes)
                     -> else: original checked fallback loop
```

Boundary rule: the pass lives in `sharp/mago/crates/native/src/` (`loops.cpp` + `bitcode.cpp` + `build.rs`) and runs on LLVM IR before LLVM's vectorization passes.

Answers to the five architecture questions:
1. Precedent: follows LLVM's LoopPredication / LoopVersioning design, matching Swift/Java JIT range-check elimination.
2. Module precedent holds for `sharp/runtime` (no runtime API changes).
3. First principles: a monotonic counted loop's bounds and overflow safety depend only on its start, step, and trip count, which can be checked once before entering the loop.
4. Current architecture supports this directly via `bitcode.cpp` and `loops.cpp` in `mago-native`.
5. Public API of `sharp-runtime` is unchanged.

Files added or modified:
- `sharp/mago/crates/native/src/`: add `loops.cpp`; modify `bitcode.cpp`, `llvm.rs` (plus `build.rs`)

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
Designs: `docs/designs/link-only-called-library-and-target-bitcode/design.md` (prerequisite `bitcode.cpp`).
Other projects: none.

## Overlaps
none

## Verification
- Native compiler tests pass, including overflow-boundary, negative-step, out-of-bounds-on-last-iteration, and aliased-list-mutation fallback tests: `cargo test --manifest-path sharp/mago/Cargo.toml -p mago-native`.
- `SPEED_CLI` scenario (`sharp-perf collect cli`, `benchmark/sharp-perf/src/collector/cli.rs`, bar `1.0005` with `10_000` instruction floor): `fib`/`words` and counted-loop benchmarks drop strictly below `origin/master`.
- `SPEED` scenario (`benchmark/speed.php`, bar `INSTRUCTION_GROWTH = 1.001` / `FAILING_GROWTH = 1.01` / `MEMORY_GROWTH = 1.029`): no compiler regression.

## Done when
- Both `origin/goal-b` commits (`9ad7e1358a3`, `73af4b38320`) are ported cleanly onto `origin/master`.
- All native compiler and runtime tests pass, including fallback paths when preconditions fail.
- `sharp-perf collect cli` shows lower instructions than `origin/master`.

## Revisions
- rev 1: Initial design porting `origin/goal-b` LLVM SCEV loop predication and counted-loop list pre-sizing (`9ad7e1358a3`, `73af4b38320`).
