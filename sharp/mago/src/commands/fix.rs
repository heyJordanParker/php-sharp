use std::collections::BTreeMap;
use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;
use mago_analyzer::code::IssueCode;
use mago_extension_api::WorkerError;
use mago_hash::HashSet;
use mago_hash::HashSetExt;
use mago_reporting::Issue;
use strum::Display;

use crate::commands::analyze::AnalyzeCommand;
use crate::commands::args::reporting::ReportingArgs;
use crate::commands::format::FormatCommand;
use crate::commands::guard::GuardCommand;
use crate::commands::lint::LintCommand;
use crate::commands::outcome::CommandOutcome;
use crate::config::Configuration;
use crate::consts::MARKUP_EXTENSION;
use crate::consts::SHARP_EXTENSION;
use crate::error::Error;

#[derive(Clone, Copy, Debug, Display)]
#[strum(serialize_all = "lowercase")]
enum FixTool {
    Guard,
    Analyze,
    Lint,
    Format,
}

#[derive(Parser, Debug)]
pub struct FixCommand {
    /// Fix these files or directories instead of the configured source paths.
    pub path: Vec<PathBuf>,

    /// Skip the guard.
    #[arg(long)]
    pub no_guard: bool,

    /// Skip the analyzer.
    #[arg(long)]
    pub no_analyze: bool,

    /// Skip the linter.
    #[arg(long)]
    pub no_lint: bool,

    /// Skip the formatter.
    #[arg(long)]
    pub no_fmt: bool,

    /// Allow potentially unsafe fixes as well as safe fixes.
    #[arg(long)]
    pub potentially_unsafe: bool,

    /// Allow all fixes, including unsafe fixes. Review the changes carefully.
    #[arg(long)]
    pub r#unsafe: bool,

    /// Stop with an error if fixes do not settle within this many passes (1-256).
    #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u32).range(1..=256))]
    pub max_passes: u32,
}

impl FixCommand {
    /// `sharp format`: every safe fix, then the formatter, until a pass changes nothing.
    pub fn every_tool(path: Vec<PathBuf>) -> Self {
        Self {
            path,
            no_guard: false,
            no_analyze: false,
            no_lint: false,
            no_fmt: false,
            potentially_unsafe: false,
            r#unsafe: false,
            max_passes: 10,
        }
    }

    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        if self.no_guard && self.no_analyze && self.no_lint && self.no_fmt {
            tracing::info!("All tools are disabled; nothing to fix.");
            return Ok(ExitCode::SUCCESS);
        }

        let reporting = ReportingArgs {
            fix: true,
            r#unsafe: self.r#unsafe,
            potentially_unsafe: self.potentially_unsafe,
            ..ReportingArgs::default()
        };

        let plain_php: Vec<PathBuf> = self.path.iter().filter(|path| !is_sharp_file(path)).cloned().collect();
        let names_only_sharp_files = !self.path.is_empty() && plain_php.is_empty();

        let mut configuration = configuration;
        let tests = std::mem::take(&mut configuration.test_paths);
        configuration.source.paths.extend(tests);
        run_until_stable(self.max_passes, |pass| {
            let mut outcome = CommandOutcome::from(ExitCode::SUCCESS);
            for (tool, disabled) in [
                (FixTool::Guard, self.no_guard),
                (FixTool::Analyze, self.no_analyze),
                (FixTool::Lint, self.no_lint),
                (FixTool::Format, self.no_fmt),
            ] {
                let reads_only_php = matches!(tool, FixTool::Guard | FixTool::Lint);
                if disabled || (reads_only_php && names_only_sharp_files) {
                    continue;
                }

                tracing::info!("Running {tool} (fix pass {pass}).");

                let result = without_failed_hosts(&mut configuration, |configuration| {
                    let path = if reads_only_php { plain_php.clone() } else { self.path.clone() };
                    let reporting = reporting.clone();
                    match tool {
                        FixTool::Guard => GuardCommand { path, reporting, ..GuardCommand::default() }
                            .execute(configuration, color_choice),
                        FixTool::Analyze => AnalyzeCommand { path, reporting, ..AnalyzeCommand::default() }
                            .execute(configuration, color_choice),
                        FixTool::Lint => LintCommand { path, reporting, ..LintCommand::default() }
                            .execute(configuration, color_choice),
                        FixTool::Format => {
                            FormatCommand { path, ..FormatCommand::default() }.execute(configuration, color_choice)
                        }
                    }
                })?;

                if result.exit_code != ExitCode::SUCCESS {
                    outcome.exit_code = ExitCode::FAILURE;
                }

                outcome.changed_files.extend(result.changed_files);
            }

            Ok(outcome)
        })
    }
}

/// Whether `path` names a PHP# file, a `.sharp` file or a `.sharphtml` view.
fn is_sharp_file(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|extension| extension == SHARP_EXTENSION || extension == MARKUP_EXTENSION)
}

/// Runs one tool of a fix pass, `run`, with every extension host of `configuration` that starts. A host that fails to
/// start or fails while the tool runs, as one that loads a file the compile refuses, is reported and left out of this
/// pass and every later one, so the fix that would clear its failure still runs.
///
/// # Errors
///
/// Returns the tool's error when no host failed.
fn without_failed_hosts(
    configuration: &mut Configuration,
    mut run: impl FnMut(Configuration) -> Result<CommandOutcome, Error>,
) -> Result<CommandOutcome, Error> {
    loop {
        match run(configuration.clone()) {
            Err(error) => {
                let Some(host) = failed_host(&error).filter(|host| configuration.extension_hosts.contains_key(host))
                else {
                    return Err(error);
                };
                if host_failure(&error).is_some_and(|failure| failure.refused_by_engine) {
                    return Err(error);
                }
                if !matches!(error, Error::FailedExtensionHost(_)) {
                    tracing::error!("{error}");
                }
                tracing::warn!("Fixing without the extension host `{host}`, which failed.");
                configuration.extension_hosts.remove(&host);
            }
            outcome => return outcome,
        }
    }
}

/// The failure of an extension host that `error` holds.
pub(crate) struct HostFailure {
    /// The host's name.
    pub(crate) host: String,
    /// Why it failed, as `could not load: …`.
    pub(crate) why: String,
    /// Whether the engine refused to load the host at all, as for a standard library built for other native bodies,
    /// which no fix in the project changes.
    pub(crate) refused_by_engine: bool,
}

impl HostFailure {
    /// The error a run reports the failure as, beside the errors of the code it checks.
    pub(crate) fn issue(&self) -> Issue {
        Issue::error(format!("The extension host `{}` failed: {}", self.host, self.why))
            .with_code(IssueCode::FailedExtensionHost.as_str())
    }
}

/// The failure of the extension host that `error` holds, when it holds one.
pub(crate) fn host_failure(error: &Error) -> Option<HostFailure> {
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(current) = cause {
        if let Some(
            failure @ (WorkerError::Load { host, .. }
            | WorkerError::Remote { host, .. }
            | WorkerError::Failed { host, .. }
            | WorkerError::Timeout { host, .. }),
        ) = current.downcast_ref::<WorkerError>()
        {
            let refused_by_engine =
                matches!(failure, WorkerError::Load { message, .. } if message.contains(ENGINE_REFUSAL));
            let why = failure.to_string();
            let why = why.strip_prefix(&format!("extension host `{host}` ")).unwrap_or(&why).to_owned();

            return Some(HostFailure { host: host.clone(), why, refused_by_engine });
        }
        cause = current.source();
    }

    None
}

/// How the engine's refusal of a project compiled against other native bodies starts, `ext/sharp/sharp.c`'s
/// `sharp_native_refusal`.
const ENGINE_REFUSAL: &str = "This project was compiled ";

/// The extension host whose failure `error` holds, when it holds one.
pub(crate) fn failed_host(error: &Error) -> Option<String> {
    if let Error::FailedExtensionHost(host) = error {
        return Some(host.clone());
    }
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(current) = cause {
        if let Some(
            WorkerError::Load { host, .. }
            | WorkerError::Remote { host, .. }
            | WorkerError::Failed { host, .. }
            | WorkerError::Timeout { host, .. },
        ) = current.downcast_ref::<WorkerError>()
        {
            return Some(host.clone());
        }
        cause = current.source();
    }

    None
}

fn run_until_stable(
    max_passes: u32,
    mut run_pass: impl FnMut(u32) -> Result<CommandOutcome, Error>,
) -> Result<ExitCode, Error> {
    let mut files = BTreeMap::new();
    let mut seen = HashSet::new();

    for pass in 1..=max_passes {
        let outcome = run_pass(pass)?;
        if outcome.changed_files.is_empty() {
            tracing::info!("No more fixes available at the selected safety level after {pass} pass(es).");
            return Ok(outcome.exit_code);
        }

        files.extend(outcome.changed_files);
        let mut hasher = DefaultHasher::new();
        files.hash(&mut hasher);
        if !seen.insert(hasher.finish()) {
            tracing::error!("Fixes keep returning to an earlier file state. Check for conflicting rules or settings.");
            return Ok(ExitCode::FAILURE);
        }
    }

    if max_passes == 256 {
        tracing::error!("Fixes did not settle after 256 passes. Please report a bug in Mago.");
    } else {
        tracing::error!("Fixes did not settle after {max_passes} passes. Increase --max-passes (up to 256).");
        if max_passes > 16 {
            tracing::warn!(
                "Running this many passes may indicate a bug in Mago or a conflicting rule. Please report a bug in Mago."
            );
        }
    }

    Ok(ExitCode::FAILURE)
}

#[cfg(test)]
mod tests {
    use mago_database::file::FileId;

    use super::*;
    use crate::commands::outcome::Carries;

    fn changed(content: u64) -> CommandOutcome {
        CommandOutcome {
            exit_code: ExitCode::SUCCESS,
            changed_files: BTreeMap::from([(FileId::new(b"test.php"), content)]),
            summary: None,
            carries: Carries::default(),
        }
    }

    #[test]
    fn defaults_to_ten_passes() {
        assert_eq!(FixCommand::parse_from(["fix"]).max_passes, 10);
    }

    #[test]
    fn continues_until_a_whole_pass_makes_no_changes() {
        let mut passes = 0;
        let result = run_until_stable(10, |pass| {
            passes = pass;
            Ok(if pass < 3 { changed(u64::from(pass)) } else { ExitCode::SUCCESS.into() })
        });

        assert_eq!(result.unwrap(), ExitCode::SUCCESS);
        assert_eq!(passes, 3);
    }

    #[test]
    fn reports_only_the_final_pass_failure_status() {
        let result = run_until_stable(10, |pass| {
            Ok(if pass == 1 {
                CommandOutcome { exit_code: ExitCode::FAILURE, ..changed(1) }
            } else {
                ExitCode::SUCCESS.into()
            })
        });

        assert_eq!(result.unwrap(), ExitCode::SUCCESS);
        assert_eq!(run_until_stable(10, |_| Ok(ExitCode::FAILURE.into())).unwrap(), ExitCode::FAILURE);
    }

    #[test]
    fn detects_repeated_states_without_treating_them_as_stable() {
        for period in [1, 2] {
            let mut passes = 0;
            let result = run_until_stable(10, |pass| {
                passes = pass;
                Ok(changed(u64::from(pass % period)))
            });

            assert_eq!(result.unwrap(), ExitCode::FAILURE);
            assert_eq!(passes, period + 1);
        }
    }

    #[test]
    fn stops_at_the_pass_limit() {
        for limit in [3, 10, 256] {
            let mut passes = 0;
            let result = run_until_stable(limit, |pass| {
                passes = pass;
                Ok(changed(u64::from(pass)))
            });

            assert_eq!(result.unwrap(), ExitCode::FAILURE);
            assert_eq!(passes, limit);
        }
    }
}
