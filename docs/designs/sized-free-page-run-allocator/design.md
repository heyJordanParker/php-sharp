# Native runtime replaces mimalloc with a sized-free Rust page-run allocator

## Request
> explore the best ideas from those worktrees & see how can we can graft the best parts to php#; open up new tickets, shape them, design them, and help orchestrate them; I do not need to approve anything that doesn't majorly change our architecture (very big shit) OR changes our specimen
(2026-12-31)

- "majorly change our architecture": replacing `mimalloc` with a custom Rust global allocator in `sharp/runtime` is an architectural change that requires Architect approval before build.
- "improve ram, cpu, total instruction count, binary size": port `origin/goal-b`'s sized-free page-run allocator (`22d3a10af60`, `5d3b51288e0`, `3fadfc5edc7`, `fe81e0f3e43`) and LLVM `AllocKind` annotations into `sharp/runtime` and `sharp/mago/crates/native`, leaving `sharp` (the compiler) on `mimalloc`.

## Related requests
- Command-line startup, peak RSS, binary size, and instructions are tracked by `benchmark/cli.sh` and `sharp-perf collect cli` (`benchmark/sharp-perf/src/collector/cli.rs`).

## Problem
Native PHP# binaries currently link `mimalloc` as their global allocator and wrap it in `sharp/runtime/src/budget.rs` to enforce `heap-hard-limit`:
1. `mimalloc` adds fixed startup latency and resident memory overhead to every native binary (a small program starts 3x slower and holds ~25% more RAM than without `mimalloc`).
2. `mimalloc` does not know the static size of PHP# runtime objects on free, cannot reuse freed pages across size classes without segment overhead, and leaves `sharp-runtime`'s allocation functions opaque to LLVM's dead-allocation elimination.
3. `budget.rs` wraps every allocation in a separate accounting layer instead of checking the hard limit inside the allocator itself.

## Why
`goal-b`'s custom Rust sized-free page-run allocator is the primary driver of `goal-b` reaching `0.66x` Rust RAM (`0.41x` baseline RAM), beating `goal-a`'s 21.6k-line vendored C `mimalloc` fork (`0.84x` Rust RAM). It drops the C `mimalloc` dependency from `sharp/runtime`, cuts small-program startup to a third and baseline RAM by a quarter, handles both Linux (`MADV_DONTNEED`) and macOS (`MADV_FREE`), and gives LLVM `AllocKind` attributes to elide dead allocations.

## Goal
Beat Rust on CPU time, peak RAM, total instruction count, and binary size in native PHP# programs.

## Current state
On `origin/master`, `sharp/runtime/Cargo.toml` links `mimalloc`, `sharp/runtime/src/budget.rs` wraps allocations for `heap-hard-limit`, and `sharp/mago/crates/native` emits unannotated runtime allocation calls.

## Root cause
Native PHP# binaries inherited a general-purpose C allocator (`mimalloc`) designed for unsized C `malloc`/`free` rather than a sized-free runtime where the compiler knows object sizes at both allocation and release sites.

## Solution
Port four clean `origin/goal-b` commits (`22d3a10af60`, `5d3b51288e0`, `3fadfc5edc7`, `fe81e0f3e43`) into `sharp/runtime` and `sharp/mago/crates/native`:
1. Replace `mimalloc` and `budget.rs` in `sharp/runtime` with a Rust global allocator (`heap.rs`, `heap/chunks.rs`, `heap/pages.rs`) built from three tiers: 40 per-thread size-class free lists up to 1 KiB, coalescing 32 MiB page runs for mid-sized allocations (with in-place growth when following pages are free and retention below peak RSS), and direct mappings for huge allocations, with `heap-hard-limit` enforced inline.
2. Annotate runtime allocation entry points with LLVM `AllocKind` attributes in `sharp/mago/crates/native` (`bitcode.cpp`, `llvm.rs`) so LLVM can elide dead heap allocations.
3. Keep `sharp` (the compiler itself) on `mimalloc`, so `benchmark/speed.php` (`MIMALLOC_SHOW_STATS`) is unaffected.

## Ways
| Requirement / Capability | CURRENT (mimalloc) | goal-b Rust page-run allocator + AllocKind | goal-a vendored C mimalloc fork (21.6k lines) |
| --- | --- | --- | --- |
| Beat Rust on RAM (0.66x vs 0.84x Rust) | no | yes | no |
| Drop C mimalloc dependency from sharp-runtime | no | yes | no |
| Cut small-program startup 3x and RAM 25% | no | yes | no |
| Inline heap-hard-limit + LLVM AllocKind elision | no | yes | no |
| Support Linux (MADV_DONTNEED) and macOS (MADV_FREE) | yes | yes | yes |

`CURRENT` pays `mimalloc` startup/RAM overhead and lacks sized-free + `AllocKind` elision. `goal-a`'s vendored C `mimalloc` fork adds 21.6k lines of forked C and still lost to `goal-b` (`0.84x` vs `0.66x` Rust RAM).

## User's perspective
Native PHP# binaries start in a third of the time, use ~25% less baseline RAM and ~0.66x Rust RAM on workloads, shrink in binary size by dropping `mimalloc`, and enforce `heap-hard-limit` identically.

## UX
None. Internal native runtime allocator replacement only.

## Architecture
Before:
```
compiled code -> runtime alloc (opaque to LLVM) -> budget.rs wrapper -> C mimalloc -> OS
```

After:
```
compiled code -> runtime sized alloc/free (LLVM AllocKind) -> sharp-runtime heap.rs (inline heap-hard-limit)
  <= 1 KiB: 40 per-thread size-class free lists (heap/chunks.rs)
  mid-size: coalescing page runs with in-place grow & peak-aware retention (heap/pages.rs)
  huge:     direct mmap/munmap (MADV_DONTNEED on Linux, MADV_FREE on macOS)
```

Boundary rule: `sharp/runtime` owns `heap.rs`, `heap/chunks.rs`, and `heap/pages.rs` for native compiled PHP# binaries; `sharp` (the compiler) keeps `mimalloc`; `mago-native` emits sized-free calls and `AllocKind` attributes.

Answers to the five architecture questions:
1. Precedent: follows Swift/jemalloc/tcmalloc tiered size-class + page-run design implemented cleanly in ~1,200 lines of Rust inside `sharp/runtime`.
2. Module precedent holds for `sharp/runtime` (pure Rust runtime with zero external C allocator dependency).
3. First principles: compiled PHP# knows exact object sizes at both allocation and deallocation, so per-thread size classes plus coalescing page runs eliminate metadata overhead and cross-size fragmentation.
4. Current architecture supports this directly by replacing `mimalloc` + `budget.rs` inside `sharp/runtime`.
5. Public API of `sharp-runtime` is unchanged.

Files added or modified:
- `sharp/runtime/`: add `src/heap.rs`, `src/heap/chunks.rs`, `src/heap/pages.rs`; delete `src/budget.rs`; modify `Cargo.toml`, `src/lib.rs`, `src/memory.rs`, `src/statics.rs`, `src/builtin.rs`, `src/string.rs`, `web/Cargo.toml`, `web/src/lib.rs`
- `sharp/mago/crates/native/src/`: modify `bitcode.cpp`, `llvm.rs`, `llvm/bitcode.rs`, `llvm/coroutine.rs`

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
- Allocator unit tests, multi-threaded stress tests, fragmentation/coalescing tests, and `heap-hard-limit` tests pass on both Linux (x86-64) and macOS (arm64): `cargo test --manifest-path sharp/runtime/Cargo.toml` and `cargo test --manifest-path sharp/mago/Cargo.toml -p mago-native`.
- `SPEED_CLI` scenario (`sharp-perf collect cli`, `benchmark/sharp-perf/src/collector/cli.rs`, bar `1.0005` with `10_000` instruction floor): `hello` startup, binary size, and peak RSS drop strictly below `origin/master` (`goal-b` hit 0.66x Rust RAM and cut small-program startup 3x and RAM 25%).
- `SPEED` scenario (`benchmark/speed.php`, bar `INSTRUCTION_GROWTH = 1.001` / `FAILING_GROWTH = 1.01` / `MEMORY_GROWTH = 1.029`): no compiler regression (`sharp` compiler stays on `mimalloc`).

## Done when
- Architect approves this proposal.
- All four `origin/goal-b` commits (`22d3a10af60`, `5d3b51288e0`, `3fadfc5edc7`, `fe81e0f3e43`) are ported cleanly onto `origin/master`.
- All runtime, web (`heap-hard-limit`), and native tests pass on both Linux and macOS.
- `sharp-perf collect cli` confirms lower instructions, binary size, and peak RSS than `origin/master`.

## Revisions
- rev 1: Initial design proposing replacement of `mimalloc` in `sharp/runtime` with `origin/goal-b`'s sized-free Rust page-run allocator and LLVM `AllocKind` annotations.
