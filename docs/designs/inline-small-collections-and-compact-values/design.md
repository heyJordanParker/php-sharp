# Inline small List/Map storage, unboxed enums, compact Decimal, and Text bit-packing

## Request

From the Round 2 convergence of `goal-a` and `goal-b` (Order 4 of 7): port inline small `List` and `Map` storage, shared empty collection singletons, unboxed enum case numbers, 1-word fast-path `Decimal`, `Text` length upper-bit packing, small-struct flattening, and specialized hash-table puts onto the native branch as one commit.

- Inline small `List` storage (`96499f41c42`, `70b11220678`): store small `List` elements inline inside the `List` object (growing into a larger inline object before switching to an out-of-line buffer), share a zero-alloc global empty `List`, shift in place on insert/remove, and reuse front-popped slots.
- Inline small `Map` storage and specialized table puts (`05f25a7c90d`, `becb7c350f2`, `8e14c931fc2`, `38dc4a2fef3`): store small `Map` entries inline in the map object, share a global empty `Map`, add `Text::same_at_once` / `Text::is_of` word-compare fast paths, double hash buckets for `4..=1024`, and specialize `put_word` / `put_text` / `set_put_word` plus enum-case pointer-word keys.
- Unboxed enum tags and flattened small structs (`57eea8f8909`, `100198d9c8d`): represent payloadless enums / unboxed enum tags as integer case numbers in `flat.rs` and `sums.rs`, and flatten all non-empty non-`Mixed` small structs.
- Compact 1-word `Decimal` (`30beda682b8`): represent typed `Decimal` / `BigInteger` as a 2-word struct `(word: i64, more: Text?)` packing <=17-digit decimals plus 6-bit scale into one `i64` word, falling back to `more` on overflow.
- `Text` length upper-bit packing (`100198d9c8d`): store byte length in the upper bits of `word` so `text_length` compiles to a single `shr` instruction instead of a 64-bit mask.

## Related requests

- Port onto the native branch as one commit after Order 3 (`closed-world-integer-ranges/design.md`) and before Order 5 (which emits alias metadata against the inline `List` layout).
- Keep `spec --native` at 134/134 and beat the native branch's baseline on instructions and peak memory.

## Problem

Every non-empty small `List` or `Map` allocates two separate heap objects (header + backing buffer), empty collections allocate on construction, payloadless enums box into heap objects, small `Decimal` values allocate heap buffers, and reading a `Text` length requires masking with a 64-bit constant.

## Why

Halves heap allocations for small `List` and `Map` values, eliminates allocations for empty collections, payloadless enums, and <=17-digit decimals, speeds up `Map`/`Set` writes and lookups, and shrinks `Text` length reads to one shift instruction.

## Goal

Make PHP# faster than Rust and use less memory than Rust across the benchmark suite while keeping 134/134 `spec --native` green.

## Current state

The native branch allocates out-of-line backing buffers for all non-empty `List` and `Map` instances, boxes payloadless enum cases, uses heap-allocated `Decimal` representations, and masks `Text` header words to read lengths.

## Root cause

Collection headers and element buffers are always separate heap allocations, enum cases and small decimals lack unboxed inline representations, and `Map`/`Set` puts dispatch generically through `Key`/`Entry`/`Slot` wrappers.

## Solution

Port `goal-b`'s inline `List`/`Map` layouts, shared empty singletons, unboxed enum tags, compact `Decimal`, and `Text` length bit-packing (`96499f41c42`, `70b11220678`, `05f25a7c90d`, `57eea8f8909`, `30beda682b8`, `100198d9c8d`) together with `goal-a`'s specialized `Map`/`Set` puts and word-compare lookup (`becb7c350f2`, `8e14c931fc2`, `38dc4a2fef3`) onto the native branch as one commit.

## Ways

| Requirement / Capability | CURRENT | A: Inline small `List`/`Map` + unboxed enums + compact `Decimal` + `Text` shift | B: Out-of-line buffers with pool allocator only |
| --- | --- | --- | --- |
| Single allocation for small `List` and `Map` | no | yes | no |
| Zero allocation for empty `List`/`Map`, payloadless enums, <=17-digit `Decimal` | no | yes | no |
| Single-instruction `Text` length (`shr`) | no | yes | no |
| `spec --native` 134/134 green | yes | yes | yes |

- CURRENT and B fail rows 1, 2, and 3: pooling still pays two allocations and pointer chasing for every small collection.

## User's perspective

Internal runtime and codegen representation change; no syntax or API change. Collection-heavy, enum-heavy, and decimal-heavy programs allocate less memory and run fewer instructions.

## UX

none (internal runtime/codegen change; no `UX.md` changes).

## Architecture

Before:

```text
List / Map -> header object -> separate heap buffer (even for 1-4 elements)
Enum       -> heap-allocated case object
Decimal    -> heap-allocated arbitrary-precision object
Text len   -> load word + 64-bit bitmask
```

After:

```text
List / Map -> empty singleton (0 allocs); small inline object (1 alloc, grows inline before out-of-line);
              specialized put_word / put_text / set_put_word + enum pointer keys
Enum       -> unboxed integer case number (flat.rs / sums.rs)
Decimal    -> 2-word (word: i64 with 6-bit scale, more: Text?) fast path (compact.rs)
Text len   -> load word + single shr
```

### Answers to the five architecture questions

1. **Single system precedent:** Yes. Follows Swift's runtime value representation precedent (`sharp/runtime/Precedent.md`: inline small buffers, unboxed enums, tagged-word small values, shared empty singletons).
2. **Module precedents hold:** Yes (`sharp/runtime/Precedent.md` and `sharp/mago/Precedent.md`).
3. **First principles:** Each collection has one canonical layout (empty singleton, inline buffer, or out-of-line buffer) with length and capacity stored once; small values fit inline without heap indirection.
4. **Architecture support:** Fits directly into `mago-native`'s `flat.rs`/`lists.rs`/`packed.rs`/`compact.rs` and `sharp-runtime`'s `value` module. Landing this as Order 4 ensures Order 5's alias metadata reads the final inline `List` layout.
5. **Simple, consistent API:** Public API of `sharp-runtime` and `sharp` is unchanged.

### Files changed

- Native compiler (`sharp/mago/crates/native/src/`): add compact.rs; update flat.rs, sums.rs, llvm.rs, llvm/lists.rs, llvm/packed.rs, llvm/constant.rs.
- Runtime (`sharp/runtime/src/`): add compact.rs; update value.rs, value/fields.rs, value/packed.rs, value/text.rs (inline small `List`/`Map`, shared empty singletons, `Text` upper-bit length, `same_at_once`/`is_of`, specialized `put_word`/`put_text`/`set_put_word` and enum-case pointer keys).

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
Designs: `docs/designs/closed-world-integer-ranges/design.md` (Order 3 of 7 on the native branch).
Other projects: none

## Overlaps

none

## Verification

1. `cargo test` in `sharp/runtime` and `sharp/mago` (`mago-native`): all tests pass, including inline-to-out-of-line `List`/`Map` growth, front-pop slot reuse, `Decimal` overflow fallback to `more`, unboxed enum equality/matching, and `Text` length decoding.
2. `spec --native` passes 134 of 134 sections.
3. Native benchmarks beat the branch's baseline before this port on instructions and peak memory.

## Done when

- Commits `96499f41c42`, `70b11220678`, `05f25a7c90d`, `57eea8f8909`, `30beda682b8`, `100198d9c8d`, `becb7c350f2`, `8e14c931fc2`, and `38dc4a2fef3` land as one commit on the native branch.
- `spec --native` passes 134 of 134 and benchmark instructions and peak memory improve over the branch's start.

## Revisions

- Rev 1: Initial design for Round 2 Order 4 of 7.
