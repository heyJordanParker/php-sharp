# B: Cranelift writes each method straight from the middle form

## Precedent: rustc with its Cranelift backend (rustc_codegen_cranelift)

rustc has the same split the native build has: a typed middle form (MIR) per function, a code writer, an object, a linker.
With `-Zcodegen-backend=cranelift` it writes code without LLVM, on x86-64 and arm64, Linux and macOS:

1. MIR passes run first, in rustc: the coroutine transform (`rustc_mir_transform/src/coroutine.rs`) turns each
   `async fn` and coroutine into a state machine, its saved locals laid out in one frame struct with a state number,
   and a resume function that switches on it. Cranelift never sees a coroutine.
2. `codegen_fn` walks each MIR block. Each local becomes a `CPlace`: a Cranelift `Variable` (SSA built by
   `cranelift-frontend` as it goes, Braun et al.), a `VarPair` for a value of two scalars, or a stack slot only when
   its address is taken. No alloca, so nothing like `sroa` is needed after.
3. `cranelift_codegen::Context::compile` runs one function at a time: legalize, the e-graph mid-end at
   `opt_level=speed` (GVN, constant folding, LICM, redundant load removal), ISLE rules lower to machine instructions,
   regalloc2 allocates registers, `MachBuffer` emits bytes. The function's IR is freed after.
4. `cranelift-object::ObjectModule` gathers functions and data into one object through the `object` crate, ELF or
   Mach-O by the triple, and the system linker links it.

B copies that whole: our MIR plays rustc's MIR, our writer plays `codegen_fn`, lld plays the system linker.

## From nothing

The facts the writer needs are all in `mir::Program`: each function's typed statements, each class's layout, each
runtime function it calls. Exceptions are already a second return value (`{ i64, ptr }`, see `fib` in `ir/fib.ll`),
not unwinding, so the writer needs no landing pads. Only two things in today's code are LLVM's and not ours:
the coroutine split (`llvm.coro.*`, 9 calls in `llvm/coroutine.rs`) and the optimizer. B takes the first into the
middle form, as rustc does, and replaces the second with Cranelift's mid-end plus its inliner.

## Parts

B1: CLIF writer, `crates/native/src/clif.rs` and `clif/`, rewriting `llvm.rs` (3,951 lines) and `llvm/` (any,
cycles, declared, facts, layouts, parse, web: about 1,200 lines) against `cranelift-frontend`. Each `mir::Local`
becomes a `Variable`; `Type::Mixed` (two words) and `MaybeInt/Float/Bool` (value and flag) become variable pairs, as
cg_clif's `VarPair`; the `{ value, thrown }` pair returns in two registers (Cranelift multi-value returns).
Checked integer ops map to `sadd_overflow`, `ssub_overflow`, `smul_overflow` then `brif` to the throw block;
`llvm.sqrt` to `sqrt`; atomic counts to `atomic_rmw`; runtime calls to imported functions; literals and class tables
to `cranelift-module` data. `room`'s allocas for out-parameters become explicit stack slots.
Cost: the largest part, about the size of what it replaces, 5,000 to 6,000 lines, mostly mechanical.

B2: Object and target, replacing `machine()` and `write` in `llvm.rs`: an `isa::lookup` for today's triples
(`arm64-apple-macosx12.0`, `x86_64/aarch64-unknown-linux-musl`), flags `opt_level=speed`, `is_pic=true`, and
`ObjectModule::finish` writing the object `link.rs` already hands to lld. No setting picks a level: one fixed in code.
Cost: about 100 lines. ⚠️ Mach-O arm64 objects from `cranelift-object` linked by `ld64.lld -dead_strip` with
`libsharp_runtime.a`: cg_clif ships on aarch64-apple-darwin, so it should hold; S3 proves it on ours.

B3: Coroutine transform in the middle form, `crates/native/src/mir/coroutine.rs`, run before B1, replacing
`llvm/coroutine.rs` (626 lines) the way rustc's `coroutine.rs` replaces LLVM's coro passes: liveness across each
`await` and `yield`, a frame struct of the locals live there plus a state number, one resume function that switches
on it, and a close function that runs each `finally` around the `yield` it stands at. The frame becomes slots of the
`Async` object itself, so the cycle collector visits saved locals where they live, and today's second copy of the
call's counted values (kept only because LLVM reuses frame slots) goes.
Cost: 600 to 1,000 lines. ⚠️ Spike S2: the frame layout the collector reads, and `finally` on close.

B4: Inlining, with Cranelift's `inline` module (Wasmtime 36, 2025): the writer first builds every function's CLIF,
then a callback says inline when the callee is small and not recursive (Go's budget: 80 nodes of the middle form),
then compiles. Cost: about 150 lines. ⚠️ Its effect on fib and on build seconds is unmeasured; S1 decides whether B4
stays (only if it closes a speed gap S1 finds).

B5: Removal: `inkwell`, the `run_passes("default<O2>")` step and every `llvm.*` intrinsic leave `mago-native`.
lld stays, so `sharp/llvm/build` still builds the LLVM libraries `lld.cpp` links. Cost: small.

## What it does to the numbers (processor seconds, 4,000 methods)

- Writing code, Linux x86-64: today about 26 (19 optimize, 7 write). TPDE's paper measures TPDE 4.27 times faster than
  Cranelift with regalloc2's default allocator and 2.68 times with its single-pass one, so B1+B2 should write the
  4,000 methods in about 0.5 to 0.8, against TPDE's 0.18. The Mac's arm64 numbers should land alike. ⚠️ S1.
- Building the LLVM module in memory (today's `emit` and `verify`) goes too; it was never measured alone.
- Peak memory: one function's CLIF at a time, plus the object's 8 to 9 MB of code and its relocations; with B4, the
  CLIF of every function at once, still tens of MB. Today 669 MB at `default<O2>` on the Mac. R8 passes by far.
- Program speed: the paper finds Cranelift's code 1.64 times faster than TPDE's on Wasm benchmarks. On fib(35), TPDE
  alone gives 46.6 ms and LLVM today 35.0. B should land between, near 35. ⚠️ S1. `words` moves under 5% whatever the
  writer, as its time is the runtime library's.

## Spikes

- S1, kills or keeps B: B1+B2 for only what `fib`, `words` and the 4,000 methods use. Measure processor seconds and peak
  memory of writing, and fib(35) and `words`, best of 7, on the Linux host and the test Mac, with and without B4.
  B dies if writing takes over 1.0, or fib runs slower than 35.0 with B4.
- S2: B3 on the `async`, `await` and `yield` tests of `crates/native/tests`, the collector's cycle tests included.
- S3: link a B2 Mach-O object with `ld64.lld` and the runtime archive, and run it.

## Fit, honestly

- R0, R3, R4, R5, R6, R8: pass by construction. One thread, no cache, one writer and no setting; Cranelift covers
  x86-64 and arm64 on Linux and macOS today.
- R1 may fail. 0.5 to 0.8 of writing is most of the build left to the front, which is X8's work; if the front and lld
  take more than about 2.2, the 3-second build fails, and TPDE's 0.18 would leave more room.
- R2 may fail on code the runtime does not dominate. Cranelift has no loop unrolling, no vectorizer and a younger
  inliner than LLVM's; fib may come out a few percent behind 35.0. Of the fast writers, it is the one whose code is
  closest to LLVM's optimizer, which is why B picks it over a one-pass writer. S1 settles it.
- R7 may fail until S2 passes: coroutines are the one place B writes logic LLVM gave us. Exceptions, cycles and the web
  server map one to one onto CLIF.
