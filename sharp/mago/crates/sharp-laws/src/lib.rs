//! The law checker of PHP#: writes each law as questions of the solver Z3, and asks them.
//!
//! `sharp build` builds a [`Reach`] from the analysis, [`translate`]s each file whose laws it checks and each file
//! those laws reach, and hands the translations to [`LawChecker::check`], which returns the issues that refuse each file
//! whose law is not proven, and keeps how each law ended in [`PROOFS`], so a law whose question is as it was is never
//! asked again. Its [`Checked`] says whether [`PROOFS`] keeps every outcome the check gave.

mod cache;
mod check;
mod issues;
mod program;
mod reach;
mod smt;
mod solve;
mod translate;
mod z3;

pub use cache::cache_root;
pub use check::Checked;
pub use check::LawChecker;
pub use check::PROOFS;
pub use check::refusals;
pub use reach::Question;
pub use reach::Reach;
pub use translate::KeptTranslation;
pub use translate::Translation;
pub use translate::translate;
