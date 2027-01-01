# Biased refcounts, incremental list release, page return, and safety fixes

## Request

From the Round 2 convergence of `goal-a` and `goal-b` (Order 1 of 7): port the biased 1-instruction reference counting, incremental list element release, `madvise` page return for excess grown buffers, fast small-size `memmove`/`memcpy`, and the two mandatory safety fixes (`AtomicUsize` `THREADED` and non-inlined `sharp_free` double-free fix) onto the native branch as one commit.

- Biased refcounts (`41ab58d4258` + mandatory fix `ce61a3fd757`): bias object reference counts by `-1` (`0` = 1 holder) so release decrements and branches on sign in one instruction, and replace `THREADED: AtomicBool` with `AtomicUsize` (`fetch_add`/`fetch_sub`) so overlapping `parallel()` runs or `serve()` cannot prematurely clear multi-threaded RC mode.
- Allocator aliasing double-free fix (`32705bced4a`): remove `#[inline(always)] free_object` in heap.rs (from Order 0's size-class heap port) and route `larger`, `give_larger`, `Object::free`, and `free_whole` through `#[inline(never)] sharp_allocate` / `sharp_free` so LLVM's `inaccessiblememonly` attribute on `sharp_allocate` cannot reorder `BINS` free-list accesses across an adjacent allocation.
- Incremental list release (`039ffe3542d`): extend spent.rs and take.rs in `mago-native` to free elements of a local-handed list as they are read rather than holding the full backing array live until loop end.
- Kernel page return (`17442cc382d`): return excess/grown list backing pages to the OS via heap/pages.rs (`2048`-byte subpages with `4096`-byte aligned `madvise(MADV_DONTNEED)` / `MADV_FREE` and `LEAST_LEFT` cutoff in heap.rs).
- Faster list release, text lookup, small `memmove`, and batched chunk scanning (`21a700403cb`, `4cf0c2d2dd8`): fast small-size (<64 B) `memmove`/`memcpy` in `sharp/runtime/memory/x86_64.S`, batched `look_where_worth()` in `chunks.rs`, and tighter list/packed-map/text release loops.

## Related requests

- Port onto the native branch (the PHP-removal branch) as one clean commit **immediately after Order 0 (`size-class-heap-allocator/design.md`)**, which provides heap.rs, heap/chunks.rs, heap/pages.rs, and llvm/memory.rs.
- Must land immediately after Order 0 because Order 6 (`0d095c11395`) and all later optimizations rely on `32705bced4a` (no double-free) and `ce61a3fd757` (thread-safe `THREADED` counter).

## Problem

On the native branch today, every object release takes an extra compare against `1` plus a `LASTING` check even in single-threaded programs, grown `List` buffers retain unused physical pages until process exit, consumed list elements stay live across iteration, and inline `free_object` beside `inaccessiblememonly` `sharp_allocate` risks double-free when an allocation immediately follows a free.

## Why

Cuts reference-counting instructions across every compiled PHP# program, reduces peak RSS on list-heavy workloads, and closes two subtle memory-safety bugs (double-free across allocation boundaries and multi-threaded `parallel()` RC race) before Orders 2 through 7 land.

## Goal

Make PHP# faster than Rust and use less memory than Rust across the benchmark suite while keeping 134/134 `spec --native` green.

## Current state

The native branch (after Order 0 lands the size-class heap) uses `1`-based refcounts (`count == 1` check on release), `AtomicBool` for `THREADED`, inlined `free_object` in heap.rs, no `madvise` page return for excess grown list buffers, and end-of-loop release for consumed list elements.

## Root cause

1. `1`-based refcounts require decrement + compare-with-zero + `LASTING` check on every release.
2. Inlining `free_object` into callers of `inaccessiblememonly` `sharp_allocate` lets LLVM reorder free-list writes past the allocation call.
3. A boolean `THREADED` flag resets to `false` when the first of two overlapping `parallel()` scopes exits.
4. Excess pages from grown `List` buffers stay resident in RSS until heap teardown.

## Solution

Port the seven `goal-b` commits (`41ab58d4258`, `ce61a3fd757`, `32705bced4a`, `039ffe3542d`, `17442cc382d`, `21a700403cb`, `4cf0c2d2dd8`) onto the native branch as one coherent commit, keeping `41ab58d4258` paired with `ce61a3fd757` and enforcing `#[inline(never)]` on `sharp_allocate`/`sharp_free`.

## Ways

| Requirement / Capability | CURRENT | A: Port all 7 commits as one unit | B: Port RC/page-return without `32705bced4a`/`ce61a3fd757` |
| --- | --- | --- | --- |
| 1-instruction biased refcount release | no | yes | yes |
| Safe overlapping `parallel()` and `serve()` | yes | yes | no |
| No double-free across adjacent `free` + `alloc` | no | yes | no |
| Excess grown list pages returned to OS (`madvise`) | no | yes | yes |
| `spec --native` 134/134 green | yes | yes | no |

- CURRENT fails rows 1, 3, and 4.
- B fails rows 2, 3, and 5: omitting `ce61a3fd757` races on overlapping `parallel()`, and omitting `32705bced4a` allows double-free hangs.

## User's perspective

Internal compiler and runtime improvement; no syntax or API change. Native PHP# binaries run fewer instructions and use less peak memory while preserving exact semantics and memory safety.

## UX

none (internal runtime and codegen change; no `UX.md` changes).

## Architecture

Before:

```text
LLVM release -> load rc, check LASTING, sub 1, cmp 0 -> sharp_free (inlined free_object)
parallel()   -> THREADED: AtomicBool (set true / set false)
List growth  -> old/excess pages held in Heap until exit
```

After:

```text
LLVM release -> sub 1 on biased rc (0 = 1 holder), branch on sign -> #[inline(never)] sharp_free
parallel()   -> THREADED: AtomicUsize (fetch_add / fetch_sub; non-zero = atomic RC)
List growth  -> pages.rs returns excess 4096-byte aligned subpages via madvise; spent.rs frees elements on read
x86_64.S     -> fast <64 B memmove/memcpy; chunks.rs batches look_where_worth()
```

### Answers to the five architecture questions

1. **Single system precedent:** Yes. Follows Swift's runtime precedent (`sharp/runtime/Precedent.md`: biased inline refcounts, atomic-only when multi-threaded, OS page return for large freed regions).
2. **Module precedents hold:** Yes (`sharp/runtime/Precedent.md` and `sharp/mago/Precedent.md`).
3. **First principles:** Each object stores one biased holder count (`0` = 1 holder), one global active-thread-scope count (`AtomicUsize`) determines atomic vs non-atomic RC, and allocator boundaries (`#[inline(never)]`) enforce LLVM's `inaccessiblememonly` contract once.
4. **Architecture support:** Native codegen (`mago-native`) and `sharp-runtime` already share the `Object` header layout and `Heap` allocator; no structural workarounds are introduced.
5. **Simple, consistent API:** Public API of `sharp-runtime` and `sharp` is unchanged.

### Files changed

- Native compiler (`sharp/mago/crates/native/src/`): update llvm.rs, llvm/borrow.rs, llvm/coroutine.rs, llvm/lists.rs, llvm/memory.rs (emit biased `-1` refcount ops and single-threaded fast path when `ending`/non-threaded), and spent.rs, take.rs (incremental list element release).
- Runtime (`sharp/runtime/src/`): update value.rs, value/text.rs, value/fields.rs, value/packed.rs (biased refcount helpers, faster release/lookup, `heads_of` threshold `16`), parallel.rs, ending.rs (`THREADED: AtomicUsize`), heap.rs, heap/chunks.rs, heap/pages.rs (non-inlined `sharp_allocate`/`sharp_free`, `madvise` page return, batched `look_where_worth()`), and memory/x86_64.S (fast `<64`-byte `memmove`/`memcpy`).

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
Designs: `docs/designs/size-class-heap-allocator/design.md` (Order 0 prerequisite providing heap.rs, chunks.rs, pages.rs, memory.rs) and `docs/designs/compact-string-packed-map-and-o1-list/design.md`.
Other projects: none

## Overlaps

none

## Verification

1. `cargo test` in `sharp/runtime` and `sharp/mago` (`mago-native`): all runtime and native tests pass, including concurrent `parallel()` RC tests and adjacent free/alloc stress tests.
2. `spec --native` passes 134 of 134 sections.
3. Native benchmarks beat the branch's baseline before this port on instructions and peak memory.

## Done when

- All 7 commits (`41ab58d4258`, `ce61a3fd757`, `32705bced4a`, `039ffe3542d`, `17442cc382d`, `21a700403cb`, `4cf0c2d2dd8`) are ported cleanly as one commit on the native branch.
- `spec --native` passes 134 of 134 and runtime/native unit tests pass.
- Benchmark instructions and peak memory improve over the branch's start.

## Revisions

- Rev 2: Rebased onto Order 0 (`size-class-heap-allocator/design.md`) and cleared stale-reference warnings.
- Rev 1: Initial design for Round 2 Order 1 of 7.
