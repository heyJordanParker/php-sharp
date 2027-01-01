# Compile PHP# to WebAssembly (wasm32-unknown-unknown) from the native compiler

## Request
> I want to write full stack apps on php# end to end, natively
(2025-12-24)
> and we have the frontend framework which completely stagnated
(2027-01-01)

- First buildable step of the frontend framework goal: add `wasm32-unknown-unknown` code generation, embedded `wasm-ld` linking, and a zero-OS `wasm32` runtime subset on top of the native build branch, so pure PHP# modules compile to standalone `.wasm` binaries runnable in any browser or JavaScript WebAssembly engine.

## Related requests
- Prerequisite for the browser-page framework design (browser `@rendermode InteractiveWebAssembly` views and DOM bridge).

## Problem
The native compiler branch compiles PHP# through LLVM to x86-64 and arm64 executables, but cannot emit WebAssembly:
1. `sharp/llvm/build:74` builds only `X86;AArch64` (`WebAssembly` target is omitted).
2. `sharp/mago/crates/native/src/lld.cpp` and `build.rs` link only `lldELF` and `lldMachO`, not `lldWasm`.
3. `sharp/mago/crates/native/src/llvm.rs` hardcodes the host 64-bit target triple and assumes 64-bit pointers in several layout/header calculations.
4. `sharp/runtime` links OS-bound dependencies (`libc`, `tokio`, `PCRE2`, `libmbfl`, `rustls`, OS `mmap`) that do not compile to `wasm32-unknown-unknown`.

## Why
Unblocks the entire frontend framework immediately with an isolated, independently testable compiler target on `boxy`, proving PHP# runs in JavaScript WebAssembly engines before layering the DOM bridge, hydration, and SvelteKit-style page compiler on top.

## Goal
"PHP# compiles to WebAssembly and supports React packages"

## Current state
On the native build branch, `mago-native` lowers PHP# MIR to LLVM IR, compiles for the host (`x86_64` or `aarch64`), and links via embedded `lld` (`elf`/`macho`) against `sharp-runtime`.

## Root cause
The native LLVM backend was built for host OS binaries only, without a `wasm32-unknown-unknown` target, `lldWasm` driver, pointer-width parameterization, or OS-free runtime slice.

## Solution
Add `wasm32-unknown-unknown` as a second target in `mago-native` alongside host native, plus an OS-free `wasm32` runtime archive:

1. **LLVM & lld (`sharp/llvm/build`, `sharp/mago/crates/native/build.rs`, `src/lld.cpp`):**
   - Enable `WebAssembly` in `sharp/llvm/build:74` (`-DLLVM_TARGETS_TO_BUILD=X86;AArch64;WebAssembly`).
   - Add `"lldWasm"` in `sharp/mago/crates/native/build.rs:29` and register `LLD_HAS_DRIVER(wasm)` + `{lld::Wasm, &lld::wasm::link}` in `src/lld.cpp`.
2. **Target-parameterized LLVM codegen (`sharp/mago/crates/native/src/llvm.rs`, `link.rs`):**
   - Add `CompileTarget::Host` vs `CompileTarget::Wasm32` (`wasm32-unknown-unknown`, `Target::initialize_webassembly`, `RelocMode::Default`, `CodeModel::Default`).
   - Parameterize pointer-width integer types (`ptr_sized_int_type`: `i32` on `wasm32`, `i64` on 64-bit host) for object headers, refcounts, lengths, and pointer arithmetic while keeping PHP# `int` as `i64` and `float` as `f64`.
   - Export designated PHP# entry points and `sharp_wasm_alloc` / `sharp_wasm_free` via `wasm-ld --no-entry --export-dynamic --gc-sections --strip-debug`.
3. **Zero-OS `wasm32` runtime (`sharp/runtime`):**
   - Gate OS-bound modules (`server`, `web`, `file`, `process`, `socket`, `network`, `child`, `signal`, `pcre`, `mbstring`, `mmap` page allocator) with `#[cfg(not(target_arch = "wasm32"))]`.
   - Compile the core pure-Rust runtime (`value` strings/lists/maps/sets/closures/objects, `cycles`, `math`, `json`, `url`, `base64`, `format`, `ctype`, `sort`, `throw`, `console`) to `wasm32-unknown-unknown` (`libsharp_runtime_wasm.a`), backed by Rust's standard wasm32 allocator (`wasm32::memory_grow`) and two minimal `env` host imports (`sharp_host_log(ptr, len)`, `sharp_host_throw(ptr, len)`).
4. **End-to-end test harness (`sharp/mago/crates/native/tests/`):**
   - Compile a PHP# test suite (arithmetic, `string`, `List`/`Map`/`Set`, classes/structs/closures, exceptions, `Console.writeLine`) to `.wasm`, instantiate it in Bun/Node `WebAssembly.instantiate`, and assert identical output to native host execution.

## Ways
| Requirement | CURRENT | LLVM `wasm32-unknown-unknown` + `lldWasm` + `cfg(wasm32)` runtime | Transpile PHP# to JavaScript |
| --- | --- | --- | --- |
| Compiles PHP# to WebAssembly | no | yes | no |
| Reuses existing MIR + LLVM + `goal-b` optimizer | yes | yes | no |
| Zero WASI / OS dependencies in browser `.wasm` | no | yes | yes |
| Preserves host native 134/134 `spec` unchanged | yes | yes | yes |

Transpiling to JS violates the goal ("PHP# compiles to WebAssembly") and duplicates all PHP# semantics (`int64`, value-type collections, ARC).

## User's perspective
Internal compiler foundation; enables `@rendermode InteractiveWebAssembly` browser pages in the frontend framework design without changing any existing CLI or host-native behavior.

## UX
None. Internal compiler target and runtime slice; browser DOM/view syntax lives in the browser-page framework design.

## Architecture
Before:
```
MIR -> llvm.rs (host X86/AArch64 only) -> lld (ELF/MachO) + sharp-runtime (OS-bound) -> native binary
```

After:
```
MIR -> llvm.rs (Host | Wasm32, parameterized ptr width)
    |-> Host:   lld (ELF/MachO) + sharp-runtime -> native binary (unchanged)
    |-> Wasm32: lld (Wasm) + libsharp_runtime_wasm.a (zero-OS core) -> .wasm module (env: log, throw)
```

Five architecture questions:
1. Precedent: follows Rust/Swift's LLVM `wasm32-unknown-unknown` + embedded `wasm-ld` target model.
2. Module precedent holds for `sharp/runtime` (Swift-style native runtime with target-sliced staticlib).
3. First principles: MIR and LLVM IR are already target-independent; only pointer width, `wasm-ld`, and OS-free runtime symbols differ for the browser.
4. Current architecture supports this directly via `llvm.rs`, `lld.cpp`, `link.rs`, and `#[cfg(not(target_arch = "wasm32"))]` in `sharp/runtime`.
5. Public API of `sharp-runtime` is unchanged.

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
Designs: browser-page framework design (consumes this `wasm32-unknown-unknown` target).
Other projects: none.

## Overlaps
none

## Verification
- `cargo build --manifest-path sharp/runtime/Cargo.toml --target wasm32-unknown-unknown --release` builds `libsharp_runtime_wasm.a` cleanly with zero OS imports.
- `cargo test --manifest-path sharp/mago/Cargo.toml -p mago-native wasm` compiles a PHP# program (arithmetic, strings, `List`/`Map`/`Set`, classes/structs/closures, exceptions, `Console.writeLine`) to `.wasm`, runs it in Node/Bun `WebAssembly.instantiate`, and asserts output matches host native execution.
- Host native `spec --native` stays 134/134 and existing `sharp-runtime` tests stay green.

## Done when
- `sharp/llvm/build`, `lld.cpp`, `mago-native`, and `sharp/runtime` compile and link PHP# to `wasm32-unknown-unknown` `.wasm` modules on the native build branch.
- End-to-end `.wasm` execution passes in Node/Bun `WebAssembly.instantiate` with identical output to native, and `spec --native` stays 134/134.

## Revisions
- rev 1: Initial design for compiling PHP# to `wasm32-unknown-unknown` from the native build branch.
