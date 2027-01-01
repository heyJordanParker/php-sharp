# Native binary size: MIR reachability tree-shaking, lazy runtime hooks, and modular tables

## Request

From the Round 2 convergence of `goal-a` and `goal-b` (Order 2 of 7): port dead-code MIR reachability pruning, lazy runtime subsystem hooks, release LTO runtime builds, and modular encoding/case/regex/Unicode tables onto the native branch as one commit, without ELF binary patching or custom `_exit`/musl-malloc interposition.

- MIR reachability and lazy runtime hooks (`df40f77c3c1`, `1dfcb5c3f02`, `13621f9c263`): prune unreachable functions and interface vtable slots (`live.rs` / `called.rs`), detect cycle-forming classes (`cycles.rs::may_form`), register `destructors`, `cycles`, `handlers`, `names`, and `waits` lazily so `--gc-sections` drops unused subsystems, and build release LTO runtime libraries (`native-release`).
- Modular encoding, case, regex, and Unicode tables (`301ddae91e7`, `4438e7b3558`, `7e992961c42`): split `mbfl` encodings, `pcre`, `ini`, `json`, `secret`, and case-conversion tables (`mb_upper`/`mb_lower`) into independently dead-strippable units; replace full Rust `std::char` tables with a 14 KB packed table; compile constant `preg_match` patterns to DFAs (`patterned.rs`) and replace PCRE in `Int.sharp` and `StringMembers.sharp`; specialize `hash("sha256"|"sha512", ...)` so unused hash algorithms are dropped.
- Explicitly excluded: `goal-a`'s ELF object binary patching (`trimmed.rs`), x86_64-musl-only `walk.rs`/`unwinder.c`, panicking `names_encodings` fallback, and `goal-b`'s `17f26742c12` (`_exit`, `.eh_frame` stripping, custom musl `malloc` interposition).

## Related requests

- Port onto the native branch as one commit after Order 1 (`biased-refcounts-and-page-return/design.md`).
- Keep `spec --native` at 134/134 and beat the native branch's baseline on binary size, instructions, and peak memory.

## Problem

Native PHP# binaries link the entire runtime (all `mbfl` encodings, PCRE2, all hash algorithms, cycle collector, destructor tables, and Rust `std::char` tables) even for small CLI programs that use none of them, inflating binary size to ~26x Rust.

## Why

Brings native PHP# binary sizes from ~26x Rust down to ~0.34x-0.44x Rust cleanly using standard linker GC and MIR reachability, with zero fragile binary patching or libc interposition.

## Goal

Make PHP# faster, smaller, and lighter on memory than Rust across the benchmark suite while keeping 134/134 `spec --native` green.

## Current state

Native builds emit all MIR functions and eagerly reference cycle-GC, destructor, encoding, regex, and Unicode tables in the linked runtime archive, preventing `--gc-sections` from stripping unused subsystems.

## Root cause

No whole-program MIR reachability pass prunes dead functions or interface methods, runtime subsystems register via eager static references instead of lazy hooks, and `mbfl`/case/Unicode tables live in monolithic translation units.

## Solution

Add MIR reachability pruning (`live.rs` / `called.rs` / `cycles.rs::may_form`), lazy subsystem registration hooks (`hook.rs`), release LTO runtime builds (`native-release`), modular `mbfl`/`pcre`/`json`/case-table compilation units, packed Unicode character tables, and compile-time constant regex DFAs (`patterned.rs`), while keeping standard unwinding and allocator behavior intact.

## Ways

| Requirement / Capability | CURRENT | A: MIR reachability + lazy hooks + modular tables | B: Add ELF patching (`trimmed.rs`) and `_exit`/musl-malloc (`17f26742c12`) |
| --- | --- | --- | --- |
| Shrinks native binaries below Rust (~0.4x) | no | yes | yes |
| Works across rustc/LLVM versions without mangled symbol patching | yes | yes | no |
| Preserves C `atexit`, stdio flushing, and standard musl `malloc` | yes | yes | no |
| `spec --native` 134/134 green | yes | yes | yes |

- CURRENT fails row 1 (~26x Rust binary size).
- B fails rows 2 and 3: `trimmed.rs` patches hardcoded rustc/libunwind mangled names and raw machine bytes, and `17f26742c12` bypasses C `atexit`/stdio flushing and replaces musl `malloc` without `align == 0` validation.

## User's perspective

Internal compiler and runtime build change; no user-facing syntax or API change. Native PHP# binaries are roughly 50x smaller and start faster.

## UX

none (internal compiler/runtime change; no `UX.md` changes).

## Architecture

Before:

```text
MIR -> emit all functions + eager runtime refs -> link monolithic runtime archive -> large binary
```

After:

```text
MIR -> live.rs / called.rs / cycles.rs::may_form (reachability + vtable + cycle pruning)
    -> emit only reached code + lazy runtime hooks (hook.rs) + patterned.rs DFAs
    -> link modular release-LTO runtime (split mbfl/case/pcre/json/hash + 14 KB packed Unicode table)
    -> lld --gc-sections drops all unreferenced subsystems
```

### Answers to the five architecture questions

1. **Single system precedent:** Yes. Follows Swift's runtime + standard LLVM LTO/`--gc-sections` dead-stripping precedent (`sharp/runtime/Precedent.md`).
2. **Module precedents hold:** Yes (`sharp/runtime/Precedent.md` and `sharp/mago/Precedent.md`).
3. **First principles:** Reachability is computed once from entry points on MIR, and each optional runtime subsystem is linked only when a reachable MIR node emits its registration hook.
4. **Architecture support:** Fits directly into `mago-native`'s MIR pipeline and `sharp-runtime`'s static library build without post-link binary patching.
5. **Simple, consistent API:** Public API of `sharp-runtime` and `sharp` is unchanged.

### Files changed

- Native compiler (`sharp/mago/crates/native/src/`): add live.rs, called.rs, cycles.rs, patterned.rs; update llvm.rs, bitcode.rs, bitcode.cpp, and builtins.rs (`digest()`).
- Native release build (`sharp/bin/`): add native-release LTO runtime build script.
- Runtime (`sharp/runtime/src/`): add hook.rs, parts.c, mbfl/case.c, value/letters.bin, and letter.rs; update destructors.rs, cycles.rs, handlers.rs, names.rs, by_name.rs, builtin.rs, mbstring.rs, and build.rs (ensure dynamic `mb_*` encoding calls fall back safely instead of panicking).
- Standard library (`sharp/composer/library/Sharp/`): remove PCRE dependency from `Int.sharp` and `StringMembers.sharp`.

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
Designs: `docs/designs/biased-refcounts-and-page-return/design.md` (Order 1 of 7 on the native branch).
Other projects: none

## Overlaps

none

## Verification

1. `cargo test` in `sharp/runtime` and `sharp/mago` (`mago-native`): all tests pass, including dynamic encoding lookup, regex DFA equivalence, and cycle-GC tests.
2. `spec --native` passes 134 of 134 sections.
3. Native benchmark binary sizes drop below Rust (~0.4x) with no regression on instructions or peak memory.

## Done when

- Commits `df40f77c3c1`, `1dfcb5c3f02`, `301ddae91e7`, `4438e7b3558`, and the clean parts of `13621f9c263` and `7e992961c42` land as one commit on the native branch (excluding `trimmed.rs`, `walk.rs`, `unwinder.c`, and `17f26742c12`).
- `spec --native` passes 134 of 134 and benchmark binary size, instructions, and peak memory beat the branch's start.

## Revisions

- Rev 1: Initial design for Round 2 Order 2 of 7.
