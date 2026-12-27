# A: PHP#'s own SSA form, written to machine code by TPDE

The native build stops handing LLVM a module. It lowers its middle form (`mir.rs`) to a flat SSA form of its own,
does the few optimizations that pay on PHP# code while it builds that form, and hands it to TPDE's one-pass code
writer through an adaptor, the way TPDE-LLVM hands it LLVM's form. LLVM leaves code writing; lld still links.

## From nothing

- The middle form is the one fact about the program. It is a typed tree with structured control flow (`If`, `Loop`,
  `Try`, `Break`), and exceptions already travel as `(value, thrown)` pairs, so no unwinding is needed in program code.
- What a writer must add: SSA values for locals, a CFG, a register for each live value, encodings, and an object file.
- What makes the program fast is decided where the types are known: in the middle form, not in a generic optimizer.
  `words` moves under 5% between `default<O2>` and nothing, because sharp/runtime (already built by rustc at `-O`)
  does its work. Only hot arithmetic in the program itself, `fib(35)`, needs optimization.
- So one walk builds SSA and optimizes, and one pass writes code. No second IR is built and thrown away.

## Precedent: TPDE (Schwarz, Kamm, Engelke, TU Munich), used as its authors mean it

TPDE is a back-end framework for any SSA IR, not only LLVM's (`docs/tpde/overview.md`, `adaptor.md`). Its own test
IR (`tpde/src/test/TestIR*.cpp`) is a second adaptor beside TPDE-LLVM. How it works:

- The user writes an IRAdaptor: iterators over functions, blocks, phis, instructions, operands, results. Values may
  have several parts (our two-word `Mixed`).
- The Analyzer makes one pass for block layout (reverse post-order, loop tree) and one for liveness intervals and
  reference counts.
- CompilerBase walks the blocks once. Each value gets a register or stack slot on first use, is freed at its last
  use, and is spilled under pressure. Phis become moves on edges. The adaptor can ask for a fixed register for a value
  that lives across a loop.
- The user writes instruction selection per op, on CompilerX64 / CompilerA64, which give prologues, the C calling
  convention (CallBuilder), constants and branches. Encoders are fadec (x86-64) and disarm (arm64). TPDE core links
  no LLVM.
- The Assembler writes ELF for x86-64 and arm64 Linux, with `.eh_frame`. It has no Mach-O and no Darwin ABI.

## Parts

- **A1: SSA builder, `crates/native/src/ssa.rs` (new, Rust), replacing `llvm.rs` `emit` and `llvm/*.rs`.** One walk
  per `Function` turns the tree into blocks, phis and about 40 ops (int, float, compare, load, store, call, atomic
  load, branch, switch, return). Locals become SSA values on the fly by Braun et al. 2013, the method Cranelift's
  frontend uses, so no stack slot exists except for `Expression::Address` locals. This is what LLVM's `sroa` gave.
  Every PHP# rule `llvm.rs` writes today moves here unchanged: counting, `(value, thrown)` pairs, `try`/`finally`
  scopes, runtime calls, `late` fields, web timeouts (`llvm/web.rs`), visit functions (`llvm/cycles.rs`), `Mixed`
  (`llvm/any.rs`), struct layouts (`llvm/layouts.rs`, by repr(C) rules; `measured` stays public for
  `tests/main.rs`). Output is flat arrays in a C layout, handed to A5 in one call. Cost: large, it ports about 5,800
  lines one for one.
- **A2: Folding while building, inside A1.** Constant folding, copy propagation, dead value removal, branches on
  constants, and an overflow check that branches on the flag of its own `add`/`sub`/`mul`. Linear, no extra pass.
  This is what `instcombine` and `simplifycfg` gave in the 39.9 ms measurement. Cost: small.
- **A3: Two whole-function rewrites on A1's form: small-method inlining and accumulator tail recursion**, copied
  from LLVM's inliner threshold and `tailcallelim`. `fib(n-1) + fib(n-2)` becomes one call and a loop, which is
  where `default<O2>` gets 35.0 against 39.9. Cost: medium. ⚠️ Whether these two close the whole gap on `fib(35)`,
  and which other programs lose to `default<O2>`'s LICM and GVN, is unknown.
- **A4: Coroutines lowered in A1, replacing `llvm.coro.*` in `llvm/coroutine.rs`.** Copies LLVM's own switch-resumed
  coroutine lowering (the one CoroSplit does today): one resume and one destroy function per `async` or `yield`
  method, a frame holding each value live across a suspend (from A1's liveness), and a state number switched on at
  entry. The `Async` object keeps its slots (`FRAME`, `RAN`, `THROWN`, `VALUE`) as sharp/runtime reads them. Since
  A1 owns the frame, LLVM's slot reuse that forced the copy for the collector goes. Cost: medium.
- **A5: TPDE compiler for PHP# SSA, `crates/native/tpde/` (new, C++20), built by the `cc` crate as `lld.cpp` is.**
  An IRAdaptor over A1's arrays, and instruction selection for A1's ops on x64 and a64, written by hand on fadec and
  disarm (no encodegen, so no LLVM at our build either). `Mixed` and `Maybe*` pass as two registers, as Rust's
  `extern "C"` passes 16-byte structs on SysV and AAPCS64. Vendors TPDE's `tpde/` core and its three deps. Cost:
  large.
- **A6: Darwin arm64 ABI in TPDE's CompilerA64.** x18 reserved, stack arguments packed by size, `_` before every
  symbol, frame pointer kept. Cost: medium. ⚠️ How much of CompilerA64 assumes AAPCS64 Linux is unknown.
- **A7: `AssemblerMachO` beside `AssemblerElf` in TPDE**, about 1,200 lines as the ELF one is: sections, symbols, and
  the arm64 relocations (`BRANCH26`, `PAGE21`, `PAGEOFF12`, `GOT_LOAD_*`). Cost: medium. ⚠️ Whether ld64.lld wants
  `__compact_unwind` or `__eh_frame` for our frames when a runtime panic passes through them is unknown.
- **A8: `llvm.rs` becomes the module that calls A1 then A5 and writes the object.** Public API unchanged:
  `write_object`, `write_web_object`, `measured`, so `commands/native.rs`, `examples/phpt_host.rs` and the tests
  change only their import. The `inkwell` dependency and the `llvm` feature's inkwell half go. `sharp/llvm/build`
  stays, because lld needs LLVM's libraries (lldELF links LLVMLTO). Cost: small.

## Our systems

- `crates/native/src/llvm.rs`, `llvm/*.rs`: changed into A1, A2, A3, A4, A8.
- `crates/native/src/link.rs`, `lld.cpp`, `sharp/llvm/build`: kept.
- `crates/native/src/interpret`: kept; `tests/interpret.rs` runs programs both in it and as native executables,
  which makes it the check for R7.
- `sharp/runtime`: kept, its C ABI is what A5 calls.

## Against the numbers in shaping.md

- Build, processor seconds for the 4,000 methods: TPDE-LLVM wrote them in 0.18 on the Linux host, reading LLVM's
  heavier in-memory form. A1 to A3 replace today's walk into LLVM's builder. Estimate 0.4 to 0.7 for A1 to A5
  together, against about 26 today on Linux and about 15 on the test Mac. ⚠️ Measured only by the spike.
- Peak memory: no LLVM module (519 MB to read, 669 MB for `default<O2>` on the Mac). A1's arrays at about 60 bytes
  per op, for the roughly 2 million ops behind 8.4 MB of code, about 120 MB, plus 8.4 MB of code.
- Program speed: A1 and A2 equal "three cleanups then TPDE", 39.9 ms on `fib(35)`. A3 is what must bring it to
  35.0 or under. `words` stays within its noise, as every writer measured so far did.

## Which R it might fail

- R2, the most at risk. LLVM's `default<O2>` runs about 90 passes; A2 and A3 copy the ones `fib` shows. A program
  whose hot loop gains from LICM, GVN or unrolling may run slower, and nobody has measured such a program yet.
  Spike: `fib(35)` and one loop over a `list<int>`, with A1 to A3 against `default<O2>`, best of 7.
- R1, if A1 costs more than its estimate: it is the one part with no measurement behind it. Spike: A1 alone on the
  4,000 methods, processor seconds.
- R3, on macOS arm64 until A6 and A7 work. Spike: one method that calls sharp/runtime, linked by ld64.lld and run.
- R7 holds by construction (A1 ports every rule, A4 the coroutines), and `tests/interpret.rs` checks it.
- R4, R5, R6 and R8 pass: one writer, no setting, no cache, less memory.
