# Unbox small immutable structs and enums, specialize lambdas, and fuse list chains

## Request
> explore the best ideas from those worktrees & see how can we can graft the best parts to php#; open up new tickets, shape them, design them, and help orchestrate them. Get those speed improvements in our main engine.
(2026-12-31)

- "graft the best parts to php#": port `origin/goal-b`'s MIR optimization passes (`3685a98fd64`, `d4f90b07840`, `b28b35c1512`, `bb422de28ce`, `cee871aa992`, `937242adf82`, `6f2b208aba6`, `d8e52ca0a39`) into `sharp/mago/crates/native` and `sharp/runtime`.
- "improve ram, cpu, total instruction count": eliminate heap allocations for small immutable structs/enums, devirtualize lambda-taking calls at MIR level, and fuse chained `filter`/`map`/`fold` list operations into a single loop.

## Related requests
- Command-line CPU, instructions, and peak RSS are tracked by `benchmark/cli.sh` and `sharp-perf collect cli` (`benchmark/sharp-perf/src/collector/cli.rs`).

## Problem
Three common PHP# patterns still allocate heap objects and intermediate collections on every step:
1. Small immutable structs and enums (up to 8 words) are heap-allocated and reference-counted even when they have no object identity and never escape as boxed references.
2. Higher-order functions taking a lambda invoke the closure indirectly through a function pointer and heap-allocated closure environment on every element.
3. Chained collection pipelines (`list.filter(...).map(...).fold(...)`) allocate an intermediate `List` for every stage instead of running one fused loop.

## Why
Unboxing small immutable structs/enums (`flat.rs`), specializing lambdas (`given.rs`), and fusing list chains (`fuse.rs`) eliminate entire classes of heap allocations and indirect calls across idiomatic PHP# code, closing the remaining gap to Rust on compute and collection workloads.

## Goal
Beat Rust on CPU time, peak RAM, and total instruction count in native PHP# programs.

## Current state
On `origin/master`, `sharp/mago/crates/native` boxes structs and enums on the heap, invokes lambdas indirectly, and materializes intermediate lists for every chained `filter`/`map`/`fold`. This ticket queues behind liveness-based local release and FBIP (`docs/designs/liveness-release-and-in-place-mutation/design.md`).

## Root cause
MIR lowering emitted uniform boxed object representations, uniform closure calls, and eager per-stage collection calls without whole-module escape/type-flatness analysis, call-site specialization, or pipeline fusion.

## Solution
Port eight clean `origin/goal-b` commits onto `origin/master` (after liveness/FBIP lands):
1. `3685a98fd64` + `d4f90b07840` + `b28b35c1512`: Add Steensgaard-based flatness analysis (new `flat.rs` under `sharp/mago/crates/native/src/`) that unboxes small immutable structs and enums (up to 8 words) into LLVM value types with zero heap allocation or refcounting.
2. `bb422de28ce` + `cee871aa992` + `937242adf82`: Add MIR-level lambda specialization (new `given.rs` under `sharp/mago/crates/native/src/`) that monomorphizes functions called with a known lambda so LLVM inlines the lambda body directly with zero closure allocation.
3. `6f2b208aba6` + `d8e52ca0a39`: Add list-chain loop fusion (new `fuse.rs` under `sharp/mago/crates/native/src/`) that fuses adjacent `filter`/`map`/`fold`/`reduce` chains into a single allocation-free loop.

## Ways
| Requirement / Capability | CURRENT | Port goal-b flat + given + fuse MIR passes | Rely on LLVM inlining alone |
| --- | --- | --- | --- |
| Unbox <=8-word immutable structs and enums | no | yes | no |
| Specialize lambda-taking calls without closure alloc | no | yes | no |
| Fuse chained filter/map/fold into one loop | no | yes | no |
| Preserve PHP# object identity and mixed interop | yes | yes | yes |

`CURRENT` and LLVM-only inlining cannot unbox refcounted runtime allocations, specialize indirect closure calls across generic runtime wrappers, or eliminate intermediate `List` allocations across chained methods.

## User's perspective
Idiomatic PHP# code using small value structs/enums and functional `filter`/`map`/`fold` pipelines runs at near-Rust speed and memory with zero language or code changes.

## UX
None. Internal MIR optimization passes only.

## Architecture
Before:
```
MIR -> boxed heap structs/enums + indirect closure calls + eager intermediate Lists -> llvm.rs
```

After:
```
MIR -> flat.rs (unbox <=8-word immutable structs/enums)
    -> given.rs (monomorphize lambda-taking calls)
    -> fuse.rs (fuse filter/map/fold chains into one loop)
    -> llvm.rs (emit scalar/struct LLVM values and tight loops)
```

Boundary rule: all three passes (`flat.rs`, `given.rs`, `fuse.rs`) operate on MIR inside `sharp/mago/crates/native/src/`; `sharp-runtime` only supplies boxing/unboxing bridges when a flat value crosses into `mixed` or dynamic code.

Answers to the five architecture questions:
1. Precedent: follows Swift's value-type lowering, generic/closure specialization, and lazy/fused collection lowering (`sharp/runtime/Precedent.md`).
2. Module precedent holds for `sharp/runtime`.
3. First principles: an identity-free value needs no heap header; a statically known lambda needs no indirect dispatch; a pipeline whose intermediate list dies immediately needs no intermediate list.
4. Current architecture supports all three passes cleanly at MIR level right before `llvm.rs`.
5. Public API of `sharp-runtime` is unchanged.

Files added or modified:
- `sharp/mago/crates/native/src/`: add `flat.rs`, `given.rs`, `fuse.rs`; modify `lib.rs`, `mir.rs`, `front.rs`, `llvm.rs`, `llvm/lists.rs`, `llvm/entries.rs`, `llvm/ends.rs`
- `sharp/runtime/src/`: modify `value.rs`, `any.rs`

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
Designs: `docs/designs/liveness-release-and-in-place-mutation/design.md` (prerequisite), `docs/designs/compact-string-packed-map-and-o1-list/design.md` (sibling value-layout graft).
Other projects: none.

## Overlaps
none

## Verification
- Native compiler and runtime test suites pass (including flat struct/enum boxing into `mixed`, recursive/self-referential types staying boxed, lambda captures, and fused list chains with exceptions/side effects): `cargo test --manifest-path sharp/mago/Cargo.toml -p mago-native` and `cargo test --manifest-path sharp/runtime/Cargo.toml`.
- `SPEED_CLI` scenario (`sharp-perf collect cli`, `benchmark/sharp-perf/src/collector/cli.rs`, bar `1.0005` with `10_000` instruction floor): instructions and peak RSS drop strictly below `origin/master` (`goal-b` reached 0.91x Rust CPU and 0.66x Rust RAM across the 32 baseline programs).
- `SPEED` scenario (`benchmark/speed.php`, bar `INSTRUCTION_GROWTH = 1.001` / `FAILING_GROWTH = 1.01` / `MEMORY_GROWTH = 1.029`): no compiler regression.

## Done when
- All eight `origin/goal-b` commits (`3685a98fd64`, `d4f90b07840`, `b28b35c1512`, `bb422de28ce`, `cee871aa992`, `937242adf82`, `6f2b208aba6`, `d8e52ca0a39`) are ported cleanly onto `origin/master`.
- All native and runtime tests pass.
- `sharp-perf collect cli` shows lower instructions and peak RSS than `origin/master`.

## Revisions
- rev 1: Initial design porting `origin/goal-b` flat structs/enums (`flat.rs`), lambda specialization (`given.rs`), and list-chain fusion (`fuse.rs`).
