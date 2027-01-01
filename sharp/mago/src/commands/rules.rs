//! `sharp debug rules` runs the rules of `sharp/mago/rules`, which are PHP#.
//!
//! `sharp/bin/build-mago --rules` compiles them to one object with one exported entry and links it into `sharp`, so they
//! run in this process.

use std::process::ExitCode;

use clap::Parser;

unsafe extern "C" {
    /// Runs the rules' `main` over the folder `sharp` runs in, and gives its exit code.
    safe fn sharp_rules() -> i32;
}

/// `sharp debug rules`.
#[derive(Parser, Debug)]
pub struct RulesCommand {}

impl RulesCommand {
    pub fn execute(self) -> ExitCode {
        u8::try_from(sharp_rules()).map_or(ExitCode::FAILURE, ExitCode::from)
    }
}
