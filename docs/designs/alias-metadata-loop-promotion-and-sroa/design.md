# Scoped alias metadata, loop register promotion, SplitValues SROA, and RC elision

## Request

From the Round 2 convergence of `goal-a` and `goal-b` (Order 5 of 7): port scoped alias metadata on loads, loop register promotion (`KeptFields`, `ForwardedReads`, `MergedPhis`), pre-inlining aggregate SROA (`SplitValues`), zero-copy slice views, getter inlining, borrowed-local RC elision, field-owned list RC elision, stateless lambda singletons, and jump-target alignment onto the native branch as one commit.

- Scoped alias metadata and loop register promotion (`9248bf3d81e`, `2f7b9bad5ce`, `c36d3abd621`, `78e7598339e`, `1569b14cae8`, `36b4dc9225b`, `86ec530aa80`, `f94c6a9ca8f`): attach `alias.scope = own` on `LoadInst`s (not `StoreInst`s) and `noalias = own` on non-mutating runtime calls; hoist list `start`/`length` before read-only loops (`kept.rs`); set `unswitch-threshold=500` for pre-allocated append loops; add `KeptFields` (`registers.cpp`), pairwise element `noalias` (`pairs.rs`), `ForwardedReads` (`forwards.cpp`), `MergedPhis` (`merges.cpp`), zero-copy `(list, start, length)` slice views (`slices.rs`), and `align-all-nofallthru-blocks=4`.
- Pre-inlining aggregate SROA (`5912bd9017d`, `1b6ccb4cbdc`): add `SplitValues` (`parts.cpp`) splitting aggregate `PHINode` and `SelectInst` values into per-field scalars before inlining.
- Getter inlining, borrowed-local RC elision, field-owned lists, and stateless lambdas (`f4dde06c6b9`, `55837fff5ad`, `9ae7a5563ae`, `cc5d6491427`, `562ef8933e9`): inline single-return getter calls (`gotten.rs`), elide retain/release for single-assignment locals rooted at an unchanged local (`borrow.rs::rests`), omit `held_alone` checks on exclusively-owned field lists (`settled.rs` + `is_own`), and emit zero-field stateless lambdas as static singletons (`single.rs`).

## Related requests

- Port onto the native branch as one commit after Order 4 (`inline-small-collections-and-compact-values/design.md`), because alias metadata reads the inline `List` layout.
- Keep `spec --native` at 134/134 and beat the native branch's baseline on instructions and peak memory.

## Problem

LLVM reloads list pointers, lengths, and object fields from memory on every loop iteration across pure runtime calls and early-exit throw blocks, keeps aggregate phis/selects boxed across branches, allocates heap objects for stateless lambdas, and retains/releases borrowed field reads.

## Why

Keeps loop-hot list headers and object fields in CPU registers, eliminates stateless closure allocations and redundant retain/release pairs, and unlocks deeper LLVM inlining and GVN across branches.

## Goal

Make PHP# faster than Rust and use less memory than Rust across the benchmark suite while keeping 134/134 `spec --native` green.

## Current state

The native branch does not emit `alias.scope`/`noalias` on pure runtime calls, cannot promote fields across loops with early-exit throws, splits aggregate phis only after inlining, allocates every stateless lambda on the heap, and retains/releases borrowed local field reads.

## Root cause

LLVM lacks alias guarantees across pure runtime calls and cannot safely sink field store-backs into throw exits without dedicated loop-simplify exits; MIR emits getter calls, stateless lambda allocations, and borrowed-local retains without exploiting whole-program field ownership or single-assignment lifetimes.

## Solution

Port `goal-b`'s alias metadata, `KeptFields`, `ForwardedReads`, `MergedPhis`, `SplitValues`, `slices.rs`, and jump alignment together with `goal-a`'s `gotten.rs`, `borrow.rs::rests`, `single.rs`, and `settled.rs`/`is_own` onto the native branch as one commit.

## Ways

| Requirement / Capability | CURRENT | A: Scoped load alias + `KeptFields`/`SplitValues` + MIR RC/lambda elision | B: Rely on stock LLVM `-O3` alone |
| --- | --- | --- | --- |
| Hoists list pointers/lengths across pure runtime calls | no | yes | no |
| Promotes loop fields across early-exit throws | no | yes | no |
| Zero-alloc stateless lambdas and borrowed getter reads | no | yes | no |
| `spec --native` 134/134 green | yes | yes | yes |

- CURRENT and B fail rows 1, 2, and 3: stock `-O3` must assume external runtime calls alias heap fields and cannot prove whole-program field ownership or stateless lambda identity.

## User's perspective

Internal compiler optimization; no syntax or API change. Loop-heavy, OOP, and lambda-heavy programs execute fewer loads, stores, allocations, and reference-count operations.

## UX

none (internal compiler change; no `UX.md` changes).

## Architecture

Before:

```text
MIR -> LLVM IR (no alias scopes, heap stateless lambdas, getter calls + RC) -> stock O3
```

After:

```text
MIR -> gotten.rs (getter inlining) + settled.rs (field ownership) + single.rs (stateless lambda singletons)
    -> slices.rs (zero-copy slice views) + borrow.rs::rests (borrowed-local RC elision)
    -> LLVM IR (alias.scope=own on LoadInst only, noalias=own on pure calls, kept.rs, pairs.rs)
    -> LLVM passes: SplitValues (pre-inline), KeptFields, ForwardedReads, MergedPhis, unswitch=500, block align=4
```

### Answers to the five architecture questions

1. **Single system precedent:** Yes. Standard LLVM alias-scope/SROA/LICM pipeline paired with Swift-style ARC/borrow elision (`sharp/runtime/Precedent.md`, `sharp/mago/Precedent.md`).
2. **Module precedents hold:** Yes.
3. **First principles:** Putting `alias.scope = own` only on `LoadInst` (never `StoreInst`) ensures `noalias = own` calls still observe prior stores while allowing loads to hoist; `KeptFields` checks `isLoopSimplifyForm()` and `BatchAAResults` mod/ref before promoting stores.
4. **Architecture support:** Fits directly into `mago-native`'s MIR and LLVM pass pipeline on top of Order 4's inline `List` layout.
5. **Simple, consistent API:** Public API of `sharp-runtime` and `sharp` is unchanged.

### Files changed

- Native compiler (`sharp/mago/crates/native/src/`): add slices.rs, llvm/kept.rs, llvm/pairs.rs, llvm/gotten.rs, llvm/single.rs, llvm/settled.rs, registers.cpp, forwards.cpp, merges.cpp, parts.cpp; update llvm.rs, llvm/memory.rs, llvm/lists.rs, llvm/exchange.rs, llvm/borrow.rs (`rests`), fuse.rs, loops.cpp, bitcode.cpp, and build.rs.
- Runtime (`sharp/runtime/src/`): update value/fields.rs as needed for `36b4dc9225b`.
- Standard library (`sharp/composer/library/Sharp/`): update `Collections/PriorityQueue.sharp` as needed for `36b4dc9225b`.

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
Designs: `docs/designs/inline-small-collections-and-compact-values/design.md` (Order 4 of 7 on the native branch).
Other projects: none

## Overlaps

none

## Verification

1. `cargo test` in `sharp/runtime` and `sharp/mago` (`mago-native`): all tests pass, including loop-exit throw store-back, getter inlining with side-effectful skipped args, and stateless lambda identity.
2. `spec --native` passes 134 of 134 sections.
3. Native benchmarks beat the branch's baseline before this port on instructions and peak memory.

## Done when

- Commits `9248bf3d81e`, `2f7b9bad5ce`, `c36d3abd621`, `78e7598339e`, `1569b14cae8`, `36b4dc9225b`, `5912bd9017d`, `1b6ccb4cbdc`, `86ec530aa80`, `f94c6a9ca8f`, `f4dde06c6b9`, `55837fff5ad`, `9ae7a5563ae`, `cc5d6491427`, and `562ef8933e9` land as one commit on the native branch.
- `spec --native` passes 134 of 134 and benchmark instructions and peak memory improve over the branch's start.

## Revisions

- Rev 1: Initial design for Round 2 Order 5 of 7.
