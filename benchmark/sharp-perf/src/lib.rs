//! sharp-perf counts PHP#'s speed: one collector that runs each suite's target under valgrind and reads its profile, a
//! history of every master commit's counts, a comparator that tells whether a commit's counts rose past their noise, and
//! a diff of two commits' profiles, function by function. It copies rustc-perf, and no user ever runs it.

pub mod collector;
pub mod compare;
pub mod diff;
pub mod history;
pub mod result;
