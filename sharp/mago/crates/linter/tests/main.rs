//! Every integration test of the linter, in one test binary: each file of `tests/` is a module.

#![allow(clippy::needless_raw_strings)]
#![allow(clippy::needless_raw_string_hashes)]

mod harness;
mod import_tracker;
mod no_trailing_space;
mod prefer_early_continue;
mod rule;
mod rule_examples;
mod rule_excludes;
