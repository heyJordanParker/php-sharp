# Native u64-limb BigInteger, in-place radix sort, and groupBy/regex/strided fusion

## Request

From the Round 2 convergence of `goal-a` and `goal-b` (Order 7 of 7): port native `u64`-limb arbitrary-precision arithmetic (`whole.rs`), copy-free large-number operations, adaptive in-place LSB radix sort for unaliased `List<int>`, and MIR loop fusion for `groupBy().map(count)`, streaming `preg_match`, and strided `chunked`/`windowed` loops onto the native branch as one commit.

- Native `u64`-limb `BigInteger` and copy-free large numbers (`4da8f6f9e83`, `ca715d1d514`): add `sharp/runtime/src/whole.rs` implementing arbitrary-precision arithmetic in machine `u64` limbs (x86_64 `div` asm with `u128` fallback, differential-tested against `num_bigint::BigInt`, delegating only >32-word products to `num_bigint`), and eliminate redundant copies in `compact.rs` and `decimal.rs` (`Number::raised`).
- Adaptive in-place `List<int>` radix sort (`42417787dfb`, `563f25d944a`): sort unaliased `List<int>` in place without allocating a rank array (`ordered.rs`, `ends.rs`, `alone.rs`) and use adaptive bit-width LSB radix sort (`DIGITS = [11, 8, 6]`) when range/size beats `8 * n * log2(n)`, falling back to comparison sort otherwise.
- MIR loop fusion for `groupBy`, `preg_match`, and strided slices (`78709c3552f`, `33e32fd832a`, `bc71838fc86`): fuse `groupBy(...).map(g => g.count())` directly into an in-place count table (`fuse/groups.rs`), stream regex matches without materializing the full match array upfront (`fuse/matches.rs` + `pcre.rs`), and fuse strided `chunked`/`windowed` iterations (`fuse.rs::leave_strides_out`).

## Related requests

- Port onto the native branch as one commit after Order 6 (`zero-alloc-characters-and-string-joins/design.md`).
- Keep `spec --native` at 134/134 and beat the native branch's baseline on instructions and peak memory.

## Problem

`BigInteger` arithmetic pays `num_bigint`'s 32-bit limb and heap-copy overhead on every operation, sorting an unaliased `List<int>` allocates a separate rank array and always runs O(n log n) comparisons, `groupBy(...).map(g => g.count())` allocates a full list per group only to count and discard it, and regex/strided iterations materialize intermediate lists before looping.

## Why

Cuts `BigInteger` workloads by over 2x (`factors` 21.7M to 8.8M instructions, 0.9x Rust), eliminates temporary list allocations in `groupBy`, regex matching, and `chunked`/`windowed` pipelines, and speeds up integer sorting with linear-time radix sort where profitable.

## Goal

Make PHP# faster than Rust and use less memory than Rust across the benchmark suite while keeping 134/134 `spec --native` green.

## Current state

The native branch delegates all `BigInteger` math to `num_bigint`, allocates rank arrays for `List<int>` sorting, materializes per-group lists for `groupBy().map(count)`, and materializes full match/chunk/window lists before iterating.

## Root cause

`num_bigint` uses 32-bit limbs and copies on every operation, `List.sort` has no unaliased in-place integer fast path, and MIR loop fusion does not yet cover `groupBy`-count, streaming regex matches, or strided chunks.

## Solution

Port `goal-b`'s `whole.rs`, `ca715d1d514`, `ordered.rs`/`ends.rs`/`alone.rs` + adaptive LSB radix sort, and `fuse/groups.rs`, `fuse/matches.rs`, and `fuse.rs` strided fusion (`4da8f6f9e83`, `ca715d1d514`, `78709c3552f`, `33e32fd832a`, `bc71838fc86`, `42417787dfb`, `563f25d944a`) onto the native branch as one commit.

## Ways

| Requirement / Capability | CURRENT | A: Native `u64` limbs + in-place radix sort + MIR fusion | B: Keep `num_bigint` and materializing stdlib loops |
| --- | --- | --- | --- |
| Machine-word `BigInteger` arithmetic beating Rust on `factors` | no | yes | no |
| Zero intermediate group/match/chunk lists in fused loops | no | yes | no |
| Linear-time in-place radix sort for dense `List<int>` | no | yes | no |
| `spec --native` 134/134 green | yes | yes | yes |

- CURRENT and B fail rows 1, 2, and 3.

## User's perspective

Internal compiler and runtime optimization; no syntax or API change. Arbitrary-precision math, sorting, grouping, and regex-scanning programs run faster and use less peak memory.

## UX

none (internal compiler/runtime change; no `UX.md` changes).

## Architecture

Before:

```text
BigInteger -> num_bigint 32-bit limbs + copies
List.sort  -> rank array + comparison sort
groupBy/regex/chunked -> materialize intermediate List -> loop
```

After:

```text
BigInteger -> whole.rs u64 limbs (x86_64 div asm / u128 fallback, >32-word mul -> num_bigint)
List.sort  -> unaliased in-place sort + adaptive LSB radix sort (fallback to comparison sort)
MIR fusion -> fuse/groups.rs (direct count map), fuse/matches.rs (streaming PCRE), fuse.rs (strided loops)
```

### Answers to the five architecture questions

1. **Single system precedent:** Yes. Extends `mago-native`'s existing MIR loop-fusion framework and `sharp-runtime`'s native algorithm library (`sharp/runtime/Precedent.md`).
2. **Module precedents hold:** Yes.
3. **First principles:** Each optimization eliminates redundant intermediate state (copies in `BigInteger`, rank arrays in sort, per-group/match/chunk lists in fusion) while keeping one exact semantic fallback.
4. **Architecture support:** Fits directly into `mago-native`'s `fuse` module and `sharp-runtime`'s `compact`/`decimal`/`pcre`/`sort` modules.
5. **Simple, consistent API:** Public API of `sharp-runtime` and `sharp` is unchanged.

### Files changed

- Native compiler (`sharp/mago/crates/native/src/`): add fuse/groups.rs, fuse/matches.rs, ordered.rs, ends.rs, alone.rs; update fuse.rs (`leave_strides_out`).
- Runtime (`sharp/runtime/src/`): add whole.rs (with randomized differential tests vs `num_bigint::BigInt`); update compact.rs, decimal.rs, pcre.rs, and sort.rs (adaptive LSB radix sort).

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
Designs: `docs/designs/zero-alloc-characters-and-string-joins/design.md` (Order 6 of 7 on the native branch).
Other projects: none

## Overlaps

none

## Verification

1. `cargo test` in `sharp/runtime` and `sharp/mago` (`mago-native`): all tests pass, including `whole.rs` differential tests vs `num_bigint::BigInt`, radix sort signed/negative/duplicate edge cases, and fused `groupBy`/regex/strided loops.
2. `spec --native` passes 134 of 134 sections.
3. Native benchmarks (`factors`, `sorting`, `windows`, `mentions`) beat the branch's baseline before this port on instructions and peak memory.

## Done when

- Commits `4da8f6f9e83`, `ca715d1d514`, `78709c3552f`, `33e32fd832a`, `bc71838fc86`, `42417787dfb`, and `563f25d944a` land as one commit on the native branch.
- `spec --native` passes 134 of 134 and benchmark instructions and peak memory improve over the branch's start.

## Revisions

- Rev 1: Initial design for Round 2 Order 7 of 7.
