//! `sharp debug rules` checks a project with the rows and types of the PHP# check, its rules among them, and prints
//! each report as `@path:line code`.

use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;

use mago_tables::project::Project;

/// `sharp debug rules`.
#[derive(Parser, Debug)]
pub struct RulesCommand {
    /// The project's folder, whose `.sharp` files the check reads.
    #[arg(default_value = ".")]
    pub folder: PathBuf,
}

impl RulesCommand {
    pub fn execute(self) -> ExitCode {
        match check(&self.folder) {
            Ok(code) => code,
            Err(error) => {
                tracing::error!("{}: {error}", self.folder.display());

                ExitCode::FAILURE
            }
        }
    }
}

fn check(folder: &Path) -> std::io::Result<ExitCode> {
    let mut project = Project::read(&[folder.to_path_buf()])?;
    let report = mago_tables::check::check(&mut project.tables, &project.packages, &mut |_, _, _| {});
    for one in &report.found {
        print(&project, one.file, one.row, one.closing, one.code)?;
    }

    Ok(if report.found.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// Prints one report as `tables-gate` prints it, so the two set beside each other.
fn print(project: &Project, file: u32, row: u32, closing: bool, code: &str) -> std::io::Result<()> {
    use std::io::Write as _;

    let (path, line) = project.line(file, row, closing)?;

    writeln!(std::io::stdout(), "@{}:{line} {code}", path.display())
}
