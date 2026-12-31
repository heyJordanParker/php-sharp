# Native binaries link only called library code with target-matched runtime bitcode

## Request
> explore the best ideas from those worktrees & see how can we can graft the best parts to php#; open up new tickets, shape them, design them, and help orchestrate them. Get those speed improvements in our main engine.
(2026-12-31)

- "graft the best parts to php#": port `origin/goal-b` commits `ccea03783bb`, `a02314b3b97`, `9beed9cefbd` (compiler/bitcode parts), and `872c09b0a6b` into `sharp/mago/crates/native` and `sharp/runtime`.
- "improve ram, cpu, total instruction count, binary size": eliminate dead runtime classes, dead library functions, linked library debug info, and missed cross-module inlining of short runtime helpers.

## Related requests
- Command-line startup, instruction count, peak RSS, and binary size are tracked by `benchmark/cli.sh` and `sharp-perf collect cli` (`benchmark/sharp-perf/src/collector/cli.rs`).

## Problem
Every native PHP# executable currently pays three fixed costs regardless of what the program actually calls:
1. The global name table registers every PHP class and built-in function unconditionally, pulling the entire runtime into every binary (11.6 MB for an empty program) and retaining debug info from linked libraries.
2. Library functions are dispatched through one monolithic table, preventing the linker from dead-stripping uncalled PHP library functions.
3. The runtime LLVM bitcode is compiled for a different target CPU than the program module on x86-64, so LLVM refuses to inline short runtime functions into compiled code, leaving a function call on every hot runtime helper.

## Why
Cutting dead runtime code drops an empty native binary from 11.6 MB to 1.2 MB, cuts startup to 0.05 ms and baseline RAM to 0.3 MB, and lets LLVM inline short runtime calls into tight loops without changing any language semantics.

## Goal
Make native PHP# binaries faster and smaller than Rust across CPU time, peak RAM, total instruction count, and binary size.

## Current state
On `origin/master`, `sharp/mago/crates/native/src/llvm.rs`, `link.rs`, `eval.rs`, `front.rs`, `builtins.rs`, `php/library.rs`, `bitcode.cpp`, and `sharp/runtime/src/names.rs`, `library.rs`, `builtin.rs` have zero drift from the common base (`3f5d01283fca`). Every binary links the full name table, full library dispatch table, library debug info, and mismatched-target bitcode.

## Root cause
Runtime name registration, library dispatch, and bitcode generation assumed a whole-runtime binary (like a PHP interpreter) instead of dead-stripping per program and matching the program's target CPU attributes.

## Solution
Port four clean `origin/goal-b` commits onto `origin/master`:
1. `ccea03783bb`: Emit the runtime name table (new `by_name.rs` under `sharp/mago/crates/native/src/llvm/`) only for classes and functions a program can look up by name, and strip debug info from linked runtime libraries (`link.rs`, `names.rs`, `eval.rs`, `date_time.rs`, `runtime/build.rs`).
2. `a02314b3b97`: Split constant-name library calls into individually linkable entry points (new `alone.rs` under `sharp/runtime/src/library/`, plus `rows.txt`, `library.rs`, `hashing.rs`, `hash.rs`, `builtins.rs`, `front.rs`, `php/library.rs`) so the linker includes only the library functions the program calls.
3. `9beed9cefbd` (compiler/bitcode parts only) + `872c09b0a6b`: Embed runtime LLVM bitcode (new `bitcode.cpp` and `llvm/bitcode.rs` in `sharp/mago/crates/native`) and match target CPU features to the program's processor so LLVM inlines short runtime functions while keeping cold panic paths out of the program's copy.

## Ways
| Requirement / Capability | CURRENT | Port goal-b commits (by_name + alone + bitcode) | Linker `--gc-sections` alone |
| --- | --- | --- | --- |
| Empty binary <= 1.5 MB (from 11.6 MB) | no | yes | no |
| Startup ~0.05 ms and ~0.3 MB RAM | no | yes | no |
| Link only called library functions | no | yes | no |
| Inline short runtime helpers on x86-64 | no | yes | no |
| Preserve dynamic lookup when program uses it | yes | yes | yes |

`CURRENT` links the full runtime and blocks cross-module inlining. `--gc-sections` alone cannot strip symbols still referenced by the monolithic name and library dispatch tables, nor fix target-CPU mismatch in bitcode.

## User's perspective
Native PHP# binaries shrink dramatically (empty binary 11.6 MB to 1.2 MB), start in 0.05 ms with 0.3 MB RAM, and run tight runtime-calling loops faster. Dynamic class and function lookups still work whenever a program uses them.

## UX
None. Internal compiler and linker optimization only.

## Architecture
Before:
```
program IR -> references monolithic names + monolithic library table
           -> links entire sharp-runtime + library debug info (11.6 MB)
           -> bitcode target-cpu mismatch -> zero runtime inlining
```

After:
```
program IR -> llvm/by_name.rs emits name entries only when program looks up by name
           -> php/library.rs calls per-function entry points in library/alone.rs
           -> link.rs strips library debug info -> dead-strips uncalled runtime (1.2 MB)
           -> bitcode.cpp aligns target-cpu & keeps panic paths external -> LLVM inlines short helpers
```

Boundary rule: `mago-native` decides which runtime symbols and name-table entries a program needs and aligns bitcode target attributes; `sharp-runtime` provides individually linkable `alone` entry points and conditional name registration.

Answers to the five architecture questions:
1. Precedent: follows Swift's static-linking model (`sharp/runtime/Precedent.md`) where binaries link only the runtime code they reach and LLVM inlines runtime primitives via bitcode.
2. Module precedents hold for both `sharp/mago` and `sharp/runtime`.
3. First principles: a program needs only the functions it calls, the name-table entries dynamic lookups can reach, and target-matched IR for inlining.
4. Current architecture supports this directly via `llvm/by_name.rs`, `library/alone.rs`, and `bitcode.cpp` with no workarounds.
5. Public API of `sharp` and `sharp-runtime` is unchanged.

Files added or modified:
- `sharp/mago/crates/native/src/`: add `llvm/by_name.rs`, `llvm/bitcode.rs`, and `bitcode.cpp`; modify `build.rs`, `builtins.rs`, `eval.rs`, `front.rs`, `link.rs`, `llvm.rs`, `php/library.rs`
- `sharp/runtime/`: add `src/library/alone.rs`; modify `build.rs`, `rows.txt`, `src/builtin.rs`, `src/classes/date_time.rs`, `src/hash.rs`, `src/library.rs`, `src/library/hashing.rs`, `src/names.rs`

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
Designs: `docs/designs/speed-request-noise-floor/design.md` (sets `SPEED_CLI` and `SPEED_REQUEST` comparison bars).
Other projects: none.

## Overlaps
none

## Verification
- Native test suite and spec suite pass: `cargo test --manifest-path sharp/runtime/Cargo.toml` and `cargo test --manifest-path sharp/mago/Cargo.toml -p mago-native`.
- `SPEED_CLI` scenario (`sharp-perf collect cli`, `benchmark/sharp-perf/src/collector/cli.rs`, bar `1.0005` with `10_000` instruction floor): `hello` binary size drops from ~11.6 MB to ~1.2 MB, startup drops to ~0.05 ms and ~0.3 MB RAM (`goal-b` baseline numbers), and `fib`/`words` instructions drop strictly below `origin/master`.
- `SPEED` scenario (`benchmark/speed.php`, bar `INSTRUCTION_GROWTH = 1.001` / `FAILING_GROWTH = 1.01` / `MEMORY_GROWTH = 1.029`): no compiler regression.

## Done when
- `origin/goal-b` commits `ccea03783bb`, `a02314b3b97`, `9beed9cefbd` (compiler/bitcode parts), and `872c09b0a6b` are ported cleanly onto `origin/master`.
- An empty native binary links at ~1.2 MB (down from 11.6 MB) and dynamic name lookups still pass all native tests.
- `sharp-perf collect cli` shows lower instructions, binary size, and RAM than `origin/master`.

## Revisions
- rev 2: Include `9beed9cefbd` (the commit that introduced `bitcode.cpp` and `llvm/bitcode.rs`) and clear stale-reference warnings.
- rev 1: Initial design porting `origin/goal-b` dead-stripping and bitcode-inlining commits (`ccea03783bb`, `a02314b3b97`, `872c09b0a6b`).
