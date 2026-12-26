//! The Lean side of the PHP# checker: translates the code a law reaches into Lean and proves each law with Lean's
//! kernel.
//!
//! `mago compile` builds a [`Reach`] from the analysis, [`translate`]s each file whose laws it checks and each file
//! those laws reach, and hands the translations to [`Lean::check`], which returns the issues that refuse each file
//! whose law is not proved, and keeps how each law's proof ended in [`PROOFS`], so a law whose proof's key holds is
//! never proved again. Its [`Checked`] says whether [`PROOFS`] keeps every outcome the check gave.

// The prototype only: it is not held to the workspace's lints.
#![allow(warnings, clippy::all, clippy::pedantic, clippy::restriction, clippy::nursery)]

#![allow(unused_imports, unused_variables, unused_mut, dead_code, clippy::all, clippy::pedantic, clippy::nursery)]

mod goal;
mod issues;
mod lean;
mod library;
mod package;
mod reach;
mod runner;
mod smt;
mod solve;
mod z3;
mod translate;

pub use lean::Checked;
pub use lean::Lean;
pub use lean::PROOFS;
pub use lean::refusals;
pub use library::cache_root;
pub use package::PACKAGE_FOLDER;
pub use reach::Question;
pub use reach::Reach;
pub use translate::KeptTranslation;
pub use translate::Translation;
pub use translate::translate;
