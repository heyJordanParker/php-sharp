# Closed-world integer range analysis, optimal division, and WholeBools/WholeCases

## Request

From the Round 2 convergence of `goal-a` and `goal-b` (Order 3 of 7): port closed-world `i64` interval analysis, Granlund-Montgomery constant division, `WholeBools`, `WholeCases`, `SureSigns`, `SplitExits`, inline math intrinsics, and post-O3 `early-cse<memssa>,simplifycfg` onto the native branch as one commit.

- Whole-program interval analysis (`261ef4dce6c`, `8580a94a94d`, `8efd88063e2`, `ef023940004`): compute sound `i64` intervals over locals, parameters, returns, and class/superclass fields (`Class::above`) under closed-world gating (`flat::is_known`), omitting provably safe overflow and `/0`/`MIN/-1` checks, emitting `udiv`/`urem` for non-negative operands, attaching `!range` metadata on loads/params/enum tags (`tags.rs`), and lowering unsigned division by constants via Granlund-Montgomery optimal multipliers (`divisions.cpp`).
- Control-flow and boolean/switch passes (`8feb9e6b73f`, `fa674f6ab72`): add `SplitExits` (`exits.cpp`), `SureSigns` (`signs.cpp`), `WholeBools` (`bools.cpp`, `i8` loads/stores with `!range [0,2)` for vectorization/memset), `WholeCases` (`cases.cpp`, exhaustive bounded switches), clamped-index loop unswitching (`staysWithin`/`staysFew`), `samesign`/`nuw` flags on non-negative index comparisons, and inline ASCII `mb_strlen(..., "UTF-8")` fast path (`sharp_text_characters`).
- Inline math intrinsics and post-O3 cleanup (`ffa0e2e3264`, `dd158d329f0`): lower `sqrt`, `abs`, `min`, `max` directly to LLVM intrinsics and `cmp+select` (`numbers.rs`) and append `function(early-cse<memssa>,simplifycfg)` after O3.
- Explicitly excluded: `goal-a`'s `COUNTED = 1 << 56` clamping (`48e349a67a0`, produces inverted interval `low > high` on `(1 << 56) + 256`), `goal-b`'s `presence.rs` (`ce5123215d2`, held until `json`/`exception` classes are exempted), and `narrow.rs` (`4106dc165b2`, held until `case_made` is hardened).

## Related requests

- Port onto the native branch as one commit after Order 2 (`native-binary-size-tree-shaking/design.md`).
- Keep `spec --native` at 134/134 and beat the native branch's baseline on instructions and peak memory.

## Problem

Every `int` addition, subtraction, multiplication, division, enum switch, and `List<bool>` loop in native PHP# currently emits conservative overflow, divide-by-zero, and default-branch checks even when closed-world dataflow proves they can never trigger.

## Why

Eliminates redundant arithmetic, bounds, and switch checks across hot loops, enables `List<bool>` vectorization and optimal constant division, and keeps overflow semantics 100% sound.

## Goal

Make PHP# faster than Rust and use less memory than Rust across the benchmark suite while keeping 134/134 `spec --native` green.

## Current state

The native branch emits checked arithmetic (`sadd.with.overflow`, etc.) and full signed division on every `int` operation, `i1` storage for `List<bool>`, and non-exhaustive switch defaults on enum matches.

## Root cause

No closed-world `i64` interval analysis feeds `!range`, `nsw`/`nuw`, `udiv`, or switch-bound metadata to LLVM, and math helpers call out to runtime functions instead of LLVM intrinsics.

## Solution

Port `goal-b`'s sound closed-world interval analyzer (`range.rs`, `ranges.rs`) and companion LLVM passes (`divisions.cpp`, `exits.cpp`, `signs.cpp`, `bools.cpp`, `cases.cpp`, `tags.rs`), plus `goal-a`'s `numbers.rs` math intrinsics and post-O3 `early-cse<memssa>,simplifycfg`, onto the native branch as one commit.

## Ways

| Requirement / Capability | CURRENT | A: Sound `ranges.rs` + LLVM passes + `numbers.rs` | B: Port `goal-a`'s `spans.rs` with `COUNTED = 1 << 56` |
| --- | --- | --- | --- |
| Eliminates provable overflow, div-by-zero, and switch checks | no | yes | yes |
| Sound on all `i64` inputs including `(1 << 56) + 256` | yes | yes | no |
| Enables `List<bool>` vectorization (`WholeBools`) and optimal `udiv` | no | yes | no |
| `spec --native` 134/134 green | yes | yes | yes |

- CURRENT fails rows 1 and 3.
- B fails rows 2 and 3: `COUNTED = 1 << 56` clamps `high` below `low` on `(1 << 56) + 256` and lacks `WholeBools`, `WholeCases`, and Granlund-Montgomery `divisions.cpp`.

## User's perspective

Internal compiler optimization; no syntax or API change. Integer-heavy, enum-heavy, and boolean-list programs run significantly fewer instructions while keeping exact PHP# overflow exceptions.

## UX

none (internal compiler change; no `UX.md` changes).

## Architecture

Before:

```text
MIR -> LLVM codegen (checked int ops, signed div, i1 bools, runtime math calls) -> O3
```

After:

```text
MIR -> range.rs + ranges.rs (closed-world i64 intervals, widening + 2 narrowing passes, Class::above)
    -> LLVM codegen (!range, nsw/nuw, samesign, udiv/urem, tags.rs, numbers.rs intrinsics, inline ASCII mb_strlen)
    -> LLVM passes: SplitExits, SureSigns, WholeBools, WholeCases, Divisions, staysWithin/staysFew
    -> O3 + function(early-cse<memssa>,simplifycfg)
```

### Answers to the five architecture questions

1. **Single system precedent:** Yes. Standard abstract-interpretation interval analysis feeding LLVM metadata and passes (consistent with `sharp/mago/Precedent.md` and `sharp/runtime/Precedent.md`).
2. **Module precedents hold:** Yes.
3. **First principles:** Each `int` local, parameter, return, and field holds one sound `[low, high]` interval computed to fixpoint under closed-world gating; every elided check and LLVM metadata attribute is derived from those intervals.
4. **Architecture support:** Fits cleanly between MIR lowering and LLVM IR emission in `mago-native` with zero workarounds. Note: ensure `class.json.is_some()` fields widen to `Every` if any runtime path constructs them outside MIR `SetField`.
5. **Simple, consistent API:** Public API of `sharp-runtime` and `sharp` is unchanged.

### Files changed

- Native compiler (`sharp/mago/crates/native/src/`): add range.rs, ranges.rs, llvm/tags.rs, llvm/numbers.rs, divisions.cpp, exits.cpp, signs.cpp, bools.cpp, cases.cpp; update front.rs, mir.rs (`Class::above`), llvm.rs, llvm/lists.rs, llvm/memory.rs, llvm/texts.rs, llvm/entries.rs, llvm/exchange.rs, loops.cpp, loops.h, bitcode.cpp, and build.rs.
- Runtime (`sharp/runtime/src/`): add `sharp_text_characters` in builtin.rs; update memory/x86_64.c (`WIDE_MOVE` `no-ivopts`).
- Standard library (`sharp/composer/library/Sharp/`): update `Date.sharp` (`.mod(...)`) and `Collections/PriorityQueue.sharp`.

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
Designs: `docs/designs/native-binary-size-tree-shaking/design.md` (Order 2 of 7 on the native branch).
Other projects: none

## Overlaps

none

## Verification

1. `cargo test` in `sharp/runtime` and `sharp/mago` (`mago-native`): all unit tests pass, including overflow boundary tests (`i64::MAX`, `i64::MIN`, `(1 << 56) + 256`), constant division, `WholeBools`, and `WholeCases`.
2. `spec --native` passes 134 of 134 sections.
3. Native benchmarks beat the branch's baseline before this port on instructions and CPU time.

## Done when

- Commits `261ef4dce6c`, `8580a94a94d`, `ef023940004`, `8efd88063e2`, `8feb9e6b73f`, `fa674f6ab72`, `ffa0e2e3264`, and the post-O3 pass from `dd158d329f0` land as one commit on the native branch.
- `spec --native` passes 134 of 134 and benchmark instructions improve over the branch's start.

## Revisions

- Rev 1: Initial design for Round 2 Order 3 of 7.
