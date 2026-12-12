//! Issue reporter and output formatting.
//!
//! This module provides the core reporter functionality that formats and outputs
//! issues in various formats. It supports multiple output targets (stdout/stderr),
//! different formatting styles (rich, medium, short, JSON, etc.), and optional
//! pagination for terminal output.
//!
//! The reporter can filter issues based on baseline files and severity levels,
//! and can sort issues for better readability.

use std::io::Write;

use mago_database::DatabaseReader;
use mago_database::ReadDatabase;

use crate::Issue;
use crate::IssueCollection;
use crate::Level;
use crate::UNSUPPRESSIBLE_ERROR;
use crate::baseline::Baseline;
use crate::color::ColorChoice;
use crate::error::ReportingError;
use crate::formatter::FormatterConfig;
use crate::formatter::ReportingFormat;
use crate::formatter::dispatch_format;
use crate::output::ReportingTarget;

/// Configuration options for the reporter.
///
/// This struct controls how issues are formatted and displayed, including
/// the output target, format style, color usage, and filtering options.
#[derive(Debug)]
pub struct ReporterConfig {
    /// The target where the report will be sent.
    pub target: ReportingTarget,

    /// The format to use for the report output.
    pub format: ReportingFormat,

    /// Color choice for the report output.
    pub color_choice: ColorChoice,

    /// Filter the output to only show issues that can be automatically fixed.
    ///
    /// When enabled, only issues that have available automatic fixes will be displayed.
    /// This is useful when you want to focus on issues that can be resolved immediately.
    pub filter_fixable: bool,

    /// Sort reported issues by severity level, rule code, and file location.
    ///
    /// By default, issues are reported in the order they appear in files.
    /// This option provides a more organized view for reviewing large numbers of issues.
    pub sort: bool,

    /// the minimum issue severity to be shown in the report.
    ///
    /// Issues below this level will be completely ignored and not displayed.
    pub minimum_report_level: Option<Level>,

    /// Optional editor URL template for OSC 8 terminal hyperlinks on file paths.
    ///
    /// Supported placeholders: `%file%` (absolute path), `%rel_file%` (workspace-relative path), `%line%`, `%column%`.
    /// Example: `"phpstorm://open?file=%file%&line=%line%"`
    pub editor_url: Option<String>,

    /// The version of the tool that reports, which a SARIF report names.
    pub tool_version: &'static str,
}

/// Status information returned after reporting issues.
///
/// This struct provides detailed statistics about the reporting operation,
/// including baseline filtering results and severity level information.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReportStatus {
    /// The number of baseline entries that no longer correspond to any current
    /// issue (i.e. dead / stale entries). Zero when the baseline is up to date.
    pub baseline_dead_issues: usize,

    /// The number of issues that were filtered out by the baseline.
    pub baseline_filtered_issues: usize,

    /// The highest severity level among the reported issues.
    pub highest_reported_level: Option<Level>,

    /// The lowest severity level among the reported issues.
    pub lowest_reported_level: Option<Level>,

    /// The total number of issues reported.
    pub total_reported_issues: usize,
}

/// The main reporter that handles formatting and outputting issues.
///
/// The reporter takes a collection of issues and outputs them according to
/// the configured format and options. It can apply baseline filtering,
/// severity filtering, and sorting before output.
#[derive(Debug)]
pub struct Reporter {
    database: ReadDatabase,
    config: ReporterConfig,
}

impl Reporter {
    /// Create a new reporter with the given database and configuration.
    #[must_use]
    pub fn new(database: ReadDatabase, config: ReporterConfig) -> Self {
        Self { database, config }
    }

    /// Report issues to the configured target.
    ///
    /// This method applies baseline filtering, severity filtering, and sorting
    /// based on the reporter configuration, then formats and outputs the issues.
    ///
    /// # Errors
    ///
    /// Returns a [`ReportingError`] if formatting or writing the issues fails.
    pub fn report(&self, issues: IssueCollection, baseline: Option<Baseline>) -> Result<ReportStatus, ReportingError> {
        let mut writer = self.config.target.resolve();
        let status = self.report_to(issues, baseline, &mut writer)?;
        // When writing to pipes, some formatters do not flush the last line of json
        writer.flush()?;

        Ok(status)
    }

    /// Report issues to a custom writer.
    ///
    /// This method allows writing to any `Write` implementation, making it useful
    /// for testing, capturing output to strings, writing to files, or streaming
    /// over network sockets.
    ///
    /// # Errors
    ///
    /// Returns a [`ReportingError`] if formatting or writing the issues fails.
    pub fn report_to<W>(
        &self,
        mut issues: IssueCollection,
        baseline: Option<Baseline>,
        writer: &mut W,
    ) -> Result<ReportStatus, ReportingError>
    where
        W: Write,
    {
        issues = in_contents(issues, &self.database);

        // Apply baseline filtering
        let mut baseline_dead_issues = 0;
        let mut baseline_filtered_issues = 0;
        if let Some(baseline) = baseline {
            let is_unsuppressible_error = |issue: &&Issue| issue.code.as_deref() == Some(UNSUPPRESSIBLE_ERROR);
            let original_count = issues.len();
            let original_warnings: Vec<Issue> = issues.iter().filter(is_unsuppressible_error).cloned().collect();
            let comparison = baseline.compare_with_issues(&issues, &self.database);
            let filtered_issues = baseline.filter_issues(issues, &self.database);
            let added_warnings = filtered_issues
                .iter()
                .filter(is_unsuppressible_error)
                .filter(|issue| !original_warnings.contains(issue))
                .count();

            baseline_filtered_issues = original_count + added_warnings - filtered_issues.len();
            baseline_dead_issues = comparison.removed_issues.len();
            issues = filtered_issues;
        }

        // Track reported issue stats before formatting
        let total_reported_issues = issues.len();
        let highest_reported_level = issues.get_highest_level();
        let lowest_reported_level = issues.get_lowest_level();

        // Early return if no issues to report
        if total_reported_issues == 0 && !self.config.format.requires_output_when_empty() {
            return Ok(ReportStatus {
                baseline_dead_issues,
                baseline_filtered_issues,
                highest_reported_level: None,
                lowest_reported_level: None,
                total_reported_issues: 0,
            });
        }

        // Build formatter config
        let formatter_config = FormatterConfig {
            color_choice: self.config.color_choice,
            sort: self.config.sort,
            minimum_level: self.config.minimum_report_level,
            filter_fixable: self.config.filter_fixable,
            editor_url: self.config.editor_url.clone(),
            tool_version: self.config.tool_version,
        };

        // Dispatch to the appropriate formatter
        dispatch_format(self.config.format, writer, &issues, &self.database, &formatter_config)?;

        Ok(ReportStatus {
            baseline_dead_issues,
            baseline_filtered_issues,
            highest_reported_level,
            lowest_reported_level,
            total_reported_issues,
        })
    }
}

/// The issues with each span in a `.sharphtml` file moved from the PHP# class the file lowers to onto the file's own
/// bytes, so each formatter points at the line and the column the author wrote. An edit in such a file is left out,
/// since its text edits the class and not the file.
fn in_contents(issues: IssueCollection, database: &ReadDatabase) -> IssueCollection {
    issues
        .into_iter()
        .map(|mut issue| {
            for annotation in &mut issue.annotations {
                let Ok(file) = database.get_ref(&annotation.span.file_id) else {
                    continue;
                };
                if file.lowered().is_none() {
                    continue;
                }

                annotation.span.start.offset = file.contents_offset(annotation.span.start.offset, false);
                annotation.span.end.offset = file.contents_offset(annotation.span.end.offset, true);
            }
            issue.edits.retain(|file_id, _| database.get_ref(file_id).is_ok_and(|file| file.lowered().is_none()));

            issue
        })
        .collect()
}
