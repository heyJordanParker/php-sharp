# Port the size-class heap allocator onto the native branch

## Request

From the Round 2 convergence and the speed-lane review of Order 1 (Order 0 of 8, approved in the custom Rust allocator decision): port `goal-b`'s size-class heap allocator chain (`22d3a10af60` through `edd0e7b4f4e`) onto the native branch as one commit so Orders 1 through 7 build cleanly on it.

- Size-class free lists (`22d3a10af60`, `06740222702`): replace per-object `mimalloc` calls for small PHP# objects with fixed size-class free lists in `heap.rs` with tight bin spacing to minimize internal fragmentation.
- Whole-page mid-sized allocation and cross-class page reuse (`5d3b51288e0`, `a9f89abbc30`): allocate mid-sized buffers in whole OS pages (`heap/pages.rs`, `heap/chunks.rs`) instead of `mimalloc`, and allow one size class to reclaim pages freed by another.
- Chunk return before large mappings and peak-aware page retention (`3fadfc5edc7`, `fe81e0f3e43`): return free chunks to the OS before mapping large blocks and retain free pages while resident usage stays below peak to avoid mmap churn.
- Deferred allocation inlining (`edd0e7b4f4e`): keep `sharp_allocate` as a call (`inaccessiblememonly`) in `llvm/memory.rs` until LLVM finishes optimizing callers.

## Related requests

- Approved by the Architect as a single Rust allocator with sized-free and page-run backing (`docs/designs/compact-string-packed-map-and-o1-list/design.md` and the custom allocator approval).
- Prerequisite for Order 1 (`biased-refcounts-and-page-return/design.md`) and Order 6 (`zero-alloc-characters-and-string-joins/design.md`).

## Problem

The native branch still routes PHP# object and mid-sized buffer allocations through `mimalloc` without size-class free lists or `heap/pages.rs` / `heap/chunks.rs`. As a result, Order 1 (`madvise` page return and `sharp_free` non-inlining) and Order 6 (`0d095c11395`) cannot be ported onto the native branch until the size-class heap exists there.

## Why

Cuts peak RSS and allocation instructions across native PHP# programs and establishes the exact `heap.rs` / `heap/chunks.rs` / `heap/pages.rs` / `llvm/memory.rs` foundation required by Order 1 and Order 6.

## Goal

Make PHP# faster than Rust and use less memory than Rust across the benchmark suite while keeping 134/134 `spec --native` green.

## Current state

The native branch allocates objects directly via `mimalloc` and has no `heap.rs`, `heap/chunks.rs`, `heap/pages.rs`, or `llvm/memory.rs` size-class allocation calls.

## Root cause

`goal-b`'s size-class heap chain (`22d3a10af60`..`edd0e7b4f4e`) was developed after the native branch forked and was never ported onto the native branch.

## Solution

Port the size-class heap commits (`22d3a10af60`, `06740222702`, `5d3b51288e0`, `a9f89abbc30`, `3fadfc5edc7`, `fe81e0f3e43`, `edd0e7b4f4e`) onto the native branch as one self-contained commit covering `heap.rs`, `heap/chunks.rs`, `heap/pages.rs`, and `llvm/memory.rs`.

## Ways

| Requirement / Capability | CURRENT | A: Port `goal-b` size-class heap chain as Order 0 | B: Rewrite Order 1 and Order 6 against `mimalloc` |
| --- | --- | --- | --- |
| Provides `heap.rs`, `chunks.rs`, `pages.rs`, `memory.rs` for Orders 1 and 6 | no | yes | no |
| Eliminates mid-sized `mimalloc` overhead and enables OS page return | no | yes | no |
| Keeps native branch aligned with `goal-b` for Rounds 2 and 3 | no | yes | no |
| `spec --native` 134/134 green | yes | yes | yes |

- CURRENT and B fail rows 1, 2, and 3: rewriting against `mimalloc` forfeits the peak-memory win and creates permanent divergence from `goal-b`.

## User's perspective

Internal runtime allocator upgrade; no syntax or API change. Native PHP# programs use less peak memory and faster allocation paths.

## UX

none (internal runtime change; no `UX.md` changes).

## Architecture

Before:

```text
LLVM alloc/free -> mimalloc (general-purpose C allocator)
```

After:

```text
LLVM alloc/free (llvm/memory.rs) -> sharp_allocate / sharp_free (heap.rs)
  -> small objects: size-class free lists with cross-class page reuse
  -> mid-sized buffers: whole-page runs (heap/pages.rs, heap/chunks.rs) with peak-aware retention
  -> large mappings: return free chunks before mmap
```

### Answers to the five architecture questions

1. **Single system precedent:** Yes. Follows Swift's runtime + sized-free page-run allocator precedent (`sharp/runtime/Precedent.md`).
2. **Module precedents hold:** Yes.
3. **First principles:** Object size is statically known at every allocation and free site, so sized-free bins and whole-page runs avoid storing per-allocation size headers and return unused pages cleanly.
4. **Architecture support:** Cleanly introduces `heap.rs`, `heap/chunks.rs`, `heap/pages.rs`, and `llvm/memory.rs` on the native branch as Order 0 before Orders 1 through 7.
5. **Simple, consistent API:** Public API of `sharp-runtime` and `sharp` is unchanged.

### Files changed

- Runtime (`sharp/runtime/src/`): add heap.rs, heap/chunks.rs, heap/pages.rs; wire `sharp_allocate`/`sharp_free` into value.rs, value/text.rs, and lib.rs.
- Native compiler (`sharp/mago/crates/native/src/`): add llvm/memory.rs; wire size-class allocation calls in llvm.rs.

### Breadboard

none

## sharp-runtime, `sharp/runtime`

### Capabilities

```diff
 - None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.
```

### Precedent

From `sharp/runtime/Precedent.md`: Swift's runtime for counted values and runtime library; PHP's own for PHP functions; `unicode-normalization` for `normalizer_normalize`. No deviations.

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

Unchanged (`sharp/runtime/Module.md`).

## Related work

Decisions: none
Designs: `docs/designs/biased-refcounts-and-page-return/design.md` (Order 1 builds directly on this heap port) and `docs/designs/zero-alloc-characters-and-string-joins/design.md` (Order 6 builds on this heap port + Order 1).
Other projects: none

## Overlaps

none

## Verification

1. `cargo test` in `sharp/runtime` and `sharp/mago` (`mago-native`): all runtime and native tests pass.
2. `spec --native` passes 134 of 134 sections.
3. Native benchmarks beat the branch's baseline before this port on peak memory and instructions.

## Done when

- The size-class heap chain (`22d3a10af60`, `06740222702`, `5d3b51288e0`, `a9f89abbc30`, `3fadfc5edc7`, `fe81e0f3e43`, `edd0e7b4f4e`) lands as one commit on the native branch.
- `spec --native` passes 134 of 134 and benchmark peak memory and instructions improve over the branch's start.

## Revisions

- Rev 1: Initial design for Order 0 (size-class heap prerequisite for Round 2 Orders 1 through 7).
