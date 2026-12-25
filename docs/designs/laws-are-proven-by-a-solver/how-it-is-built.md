# What goes with Lean, and where cvc5 comes from

## What goes

- `crates/sharp-lean/lean`, `generate-imports.lean`, `goal.rs`, `runner.rs`, and what `library.rs` does for Lean.
- The Lean of every CI job and image: `.github/actions/setup-lean`, and the step that writes `Imports.lean`.
- `.sharp/.lean` and the law checker's folder in the cache.
- Section 28.1 of the spec, "Lean files". Section 28 says "a solver" where it says Lean.

## Where cvc5 comes from

PHP#'s build takes the project's own release 1.5.0 for Linux on x86-64 and arm64 and for macOS, pinned by SHA-256, without its GPL parts. Its licence is BSD, and the archive carries it. It is 22 MB, 7.9 MB compressed.

**Why cvc5,** where Dafny ships Z3: Z3 5.5 left 2 of the 817 laws open after 5 s each, both on a `Map`, and is twice as large.
