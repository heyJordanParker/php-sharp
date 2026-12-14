use std::process::ExitCode;

use clap::Parser;

/// A verb a later slice builds: it takes any arguments, and exits 1 saying which issue builds it.
#[derive(Parser, Debug)]
pub struct NotBuilt {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    pub arguments: Vec<String>,
}

impl NotBuilt {
    pub fn execute(&self, verb: &str, issue: u32) -> ExitCode {
        eprintln!("error: sharp {verb} is not built yet (#{issue}).");

        ExitCode::FAILURE
    }
}
