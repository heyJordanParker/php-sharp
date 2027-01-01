# Zero-alloc characters, stack substring views, string joins, and fast formatting

## Request

From the Round 2 convergence of `goal-a` and `goal-b` (Order 6 of 7): port character-as-integer lowering, zero-copy substring views, flattened and specialized string joins, in-place string splicing, short-text loop buffers, single-call console line writes, SWAR digit formatting, and on-demand `TimeZone` lookup onto the native branch as one commit.

- Characters as integers and zero-copy substring views (`444a9697188`, `75b0992e43c`, `47dd45566b1`): represent indexed/iterated characters as `i64` code units instead of allocating 1-char `Text` objects (`characters.rs`), use zero-copy substring views for 1-byte texts (`views.rs`), and specialize functions called with constant `bool` branch flags (`asked.rs`).
- Flattened and specialized string joins plus in-place splicing (`23ae7583ab5`, `0089b7dda08`, `01bb1f64289`, `af54ea93c69`, `3690091f4d2`, `0d095c11395`, `1d409ce999c`): flatten string-building callees (such as `Date.toString`) into the caller's join (`joined.rs`, including loop re-copy fix `01bb1f64289`), join up to 4 texts in place, generate specialized internal IR joiners (`join.<kinds>`) for up to 12 parts, splice single-byte strings in place (`splice.rs`, `chosen.rs`), speed up short-text allocation and digit counting (`0d095c11395`, safe because Order 1 already landed `32705bced4a`), and load `TimeZone` entries on demand instead of loading the entire tzdb.
- Fast console line writes, loop string builders, and SWAR digit formatting (`cd68fbd03aa`, `0ddfa2b6c7f`, `d267a80b73d`, `eb076d151dc`): replace multi-call console line output with stack-buffered single-call `sharp_console_write_line`, hoist loop string-append end pointers (`Growing` / `Growing.short`), and add SWAR `few_digits` integer formatting plus ASCII `Text::cased`.

## Related requests

- Port onto the native branch as one commit after Order 5 (`alias-metadata-loop-promotion-and-sroa/design.md`), relying on Order 1's `32705bced4a` double-free fix for `0d095c11395`.
- Keep `spec --native` at 134/134 and beat the native branch's baseline on instructions and peak memory.

## Problem

Scanning a string character by character allocates a 1-byte heap `Text` per character, string interpolation builds stack `Part` arrays and dispatches dynamically, `toString()` callees allocate intermediate strings before joining, `Console.writeLine` makes multiple lock/write calls, and `TimeZone` loads the whole tzdb upfront.

## Why

Cuts string-heavy and parsing workloads by 30-50% in instructions and allocations (e.g., `tokens` 86M to 63M, `zones` 142M to 66M) while preserving full UTF-8 and aliasing semantics.

## Goal

Make PHP# faster than Rust and use less memory than Rust across the benchmark suite while keeping 134/134 `spec --native` green.

## Current state

The native branch allocates 1-char `Text` objects on string indexing, allocates intermediate strings for `substring`/`toString`/joins, calls multiple runtime functions per `Console.writeLine`, and loads the full timezone database on first timezone use.

## Root cause

MIR lowers character reads and substrings directly to heap-allocating `Text` runtime calls, string joins dispatch through a generic runtime `Part` array, and `TimeZone` eagerly parses the entire tzdb.

## Solution

Port `goal-b`'s `characters.rs`, `views.rs`, `asked.rs`, `joined.rs`, `splice.rs`, `chosen.rs`, specialized IR `join.<kinds>`, short-text/digit fast paths, and lazy `TimeZone` loading together with `goal-a`'s `sharp_console_write_line`, `Growing`/`Growing.short`, and SWAR `few_digits` onto the native branch as one commit.

## Ways

| Requirement / Capability | CURRENT | A: Unboxed chars + zero-copy views + specialized joins + lazy tzdb | B: Runtime-only string interning cache |
| --- | --- | --- | --- |
| Zero heap allocation for character loops and 1-byte substring slices | no | yes | no |
| Flattened `toString` joins and specialized `join.<kinds>` | no | yes | no |
| Preserves full UTF-8 multi-byte and copy-on-write fallback | yes | yes | yes |
| `spec --native` 134/134 green | yes | yes | yes |

- CURRENT and B fail rows 1 and 2: interning still pays hash-table lookup and runtime call overhead on every character and substring.

## User's perspective

Internal compiler and runtime optimization; no syntax or API change. Text parsing, formatting, CLI output, and timezone code run faster and allocate far fewer temporary strings.

## UX

none (internal compiler/runtime change; no `UX.md` changes).

## Architecture

Before:

```text
s[i] / substring / toString / join -> heap Text allocs + generic Part array dispatch
Console.writeLine                  -> begin_line + write + end_line calls
TimeZone                           -> eager full tzdb load
```

After:

```text
MIR -> characters.rs (i64 code units) + views.rs (1-byte zero-copy views) + asked.rs (bool specialization)
    -> joined.rs (flattened callee joins) + splice.rs / chosen.rs (in-place 1-byte edits)
    -> llvm/texts.rs (specialized join.<kinds> up to 12 parts, Growing / Growing.short loop buffers)
Runtime -> sharp_console_write_line (1024 B stack buffer), SWAR few_digits, on-demand single TimeZone load
```

### Answers to the five architecture questions

1. **Single system precedent:** Yes. Follows Swift's runtime string/view/buffer precedent (`sharp/runtime/Precedent.md`) and PHP's exact UTF-8 semantics.
2. **Module precedents hold:** Yes.
3. **First principles:** Every string optimization guards on single-byte ASCII and unique ownership at the boundary, falling back to the single canonical UTF-8 `Text` path otherwise.
4. **Architecture support:** Fits directly into `mago-native`'s MIR/LLVM text pipeline and `sharp-runtime`'s `text`/`console`/`date` modules on top of Order 1's `32705bced4a` allocator boundary.
5. **Simple, consistent API:** Public API of `sharp-runtime` and `sharp` is unchanged.

### Files changed

- Native compiler (`sharp/mago/crates/native/src/`): add characters.rs, views.rs, asked.rs, joined.rs, splice.rs, chosen.rs; update llvm/texts.rs, llvm/kept.rs, llvm/letters.rs, steady.rs, and llvm.rs.
- Runtime (`sharp/runtime/src/`): update value/text.rs (in-place splice, short-text/digit fast paths, SWAR `few_digits`, `Text::cased`, `sharp_text_lift`/`lay`), console.rs (`sharp_console_write_line`), date.rs (on-demand single `TimeZone` lookup), heap.rs, and memory/x86_64.c.
- Standard library (`sharp/composer/library/Sharp/`): update `Time/TimeZone.sharp` for on-demand zone lookup.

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
Designs: `docs/designs/biased-refcounts-and-page-return/design.md` (Order 1 safety fix `32705bced4a`) and `docs/designs/alias-metadata-loop-promotion-and-sroa/design.md` (Order 5 of 7).
Other projects: none

## Overlaps

none

## Verification

1. `cargo test` in `sharp/runtime` and `sharp/mago` (`mago-native`): all tests pass, including UTF-8 multi-byte fallback, SWAR `few_digits` edge cases (`i64::MIN`, `0`, `i64::MAX`), `joined` loop non-recopying, and `TimeZone` lookups.
2. `spec --native` passes 134 of 134 sections.
3. Native benchmarks (`tokens`, `zones`, `csv`, `bookings`) beat the branch's baseline before this port on instructions and peak memory.

## Done when

- Commits `444a9697188`, `75b0992e43c`, `47dd45566b1`, `23ae7583ab5`, `0089b7dda08`, `01bb1f64289`, `af54ea93c69`, `3690091f4d2`, `0d095c11395`, `1d409ce999c`, `cd68fbd03aa`, `0ddfa2b6c7f`, `d267a80b73d`, and `eb076d151dc` land as one commit on the native branch.
- `spec --native` passes 134 of 134 and benchmark instructions and peak memory improve over the branch's start.

## Revisions

- Rev 1: Initial design for Round 2 Order 6 of 7.
