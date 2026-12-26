# What goes with Lean, and where cvc5 comes from

## What goes

- `crates/sharp-lean/lean`, `generate-imports.lean`, `goal.rs`, `runner.rs`, and what `library.rs` does for Lean.
- The Lean of every CI job and image: `.github/actions/setup-lean`, and the step that writes `Imports.lean`.
- `.sharp/.lean` and the law checker's folder in the cache.
- Section 28.1 of the spec, "Lean files". Section 28 says "a solver" where it says Lean.

## Time and load

Each core has a thread with a solver of its own. All 817 laws together held 130 MB. A solver program for each core took the same time and up to 64 MB each. A save that proves one law spends 3 ms on it.

These runs are without the time to write the questions. Today's translation for Lean takes 0.2 s of one core.

## The runs

All 817 laws, on 20 threads with a limit of 40,000 steps:

- **Linux:** 0.20 to 0.22 s, 3.6 to 3.9 s of processor time, 130 to 134 MB, at a load of 25 to 53.
- **Mac:** 0.23 to 0.28 s, 3.8 s, 127 to 135 MB, at a load of 23.
- **Each law turned false, all at once:** 0.37 s on Linux, 0.42 s on the Mac. 784 of the 817 show their values.
- **The 33 that stay open, one at a time:** 0.13 s at most on Linux.
- **With a proof of each, and Ethos to read it:** 1.8 to 2.0 s to write them and 1.1 to 1.3 s to read them. For one law, 16 to 19 ms and 41 to 46 ms.
- **Lean:** 24.2 s, at a load of 11.

## Where cvc5 comes from

PHP#'s build takes the project's own release 1.5.0 for Linux on x86-64 and arm64 and for macOS, pinned by SHA-256, without its GPL parts. Its licence is BSD, and the archive carries it. Its libraries are static and add about 30 MB to `sharp`, 11 MB compressed. The number libraries in it, GMP and MPFR, are LGPL: PHP#'s source is public, so anyone can link `sharp` again with their own. The archive carries both licences.

A prototype linked it into a C++ program with a thread for each core. Each thread makes a new `TermManager` for each law: one that is kept took longer and held 224 MB in place of 130.

**Why cvc5,** where Dafny ships Z3: Z3 5.5 left 2 of the 817 laws open after 5 s each, both on a `Map`, and is twice as large.
