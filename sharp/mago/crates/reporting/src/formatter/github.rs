use std::borrow::Cow;
use std::io::Write;

use mago_database::DatabaseReader;
use mago_database::ReadDatabase;
use mago_database::file::HasFileId;

use crate::IssueCollection;
use crate::Level;
use crate::error::ReportingError;
use crate::formatter::Formatter;
use crate::formatter::FormatterConfig;
use crate::formatter::utils::long_message;

/// Formatter that outputs issues in GitHub Actions workflow commands format.
pub(crate) struct GithubFormatter;

/// Escape a GitHub workflow-command message.
///
/// This mirrors `@actions/core`'s `escapeData`: `%` must be escaped before the
/// encoded forms are introduced, while carriage returns and line feeds must
/// never reach the runner as physical line boundaries.
fn escape_data(input: &str) -> Cow<'_, str> {
    if !input.bytes().any(|byte| matches!(byte, b'%' | b'\r' | b'\n')) {
        return Cow::Borrowed(input);
    }

    let mut escaped = String::with_capacity(input.len());
    for character in input.chars() {
        match character {
            '%' => escaped.push_str("%25"),
            '\r' => escaped.push_str("%0D"),
            '\n' => escaped.push_str("%0A"),
            character => escaped.push(character),
        }
    }

    Cow::Owned(escaped)
}

/// Escape a GitHub workflow-command property value.
///
/// Properties use comma and colon as delimiters in addition to sharing the
/// message escaping rules, so those characters must also be encoded.
fn escape_property(input: &str) -> Cow<'_, str> {
    if !input.bytes().any(|byte| matches!(byte, b'%' | b'\r' | b'\n' | b':' | b',')) {
        return Cow::Borrowed(input);
    }

    let mut escaped = String::with_capacity(input.len());
    for character in input.chars() {
        match character {
            '%' => escaped.push_str("%25"),
            '\r' => escaped.push_str("%0D"),
            '\n' => escaped.push_str("%0A"),
            ':' => escaped.push_str("%3A"),
            ',' => escaped.push_str("%2C"),
            character => escaped.push(character),
        }
    }

    Cow::Owned(escaped)
}

impl Formatter for GithubFormatter {
    fn format(
        &self,
        writer: &mut dyn Write,
        issues: &IssueCollection,
        database: &ReadDatabase,
        config: &FormatterConfig,
    ) -> Result<(), ReportingError> {
        for issue in crate::formatter::utils::filter_issues(issues, config, false) {
            let level = match &issue.level {
                Level::Note => "notice",
                Level::Help => "notice",
                Level::Warning => "warning",
                Level::Error => "error",
            };

            let properties = match issue.primary_annotation() {
                Some(annotation) => {
                    let file = database.get(&annotation.span.file_id())?;
                    let start_line = file.line_number(annotation.span.start.offset) + 1;
                    let end_line = file.line_number(annotation.span.end.offset) + 1;
                    let start_col = file.column_number(annotation.span.start.offset) + 1;
                    let end_col = file.column_number(annotation.span.end.offset) + 1;

                    let name = String::from_utf8_lossy(&file.name);
                    let name = escape_property(&name);
                    if let Some(code) = issue.code.as_ref() {
                        let code = escape_property(code);
                        format!(
                            "file={name},line={start_line},endLine={end_line},col={start_col},endColumn={end_col},title={code}"
                        )
                    } else {
                        format!("file={name},line={start_line},endLine={end_line},col={start_col},endColumn={end_col}")
                    }
                }
                None => {
                    if let Some(code) = issue.code.as_ref() {
                        let code = escape_property(code);
                        format!("title={code}")
                    } else {
                        String::new()
                    }
                }
            };

            let message = long_message(issue, true);
            let message = escape_data(&message);

            if properties.is_empty() {
                writeln!(writer, "::{level}::{message}")?;
            } else {
                writeln!(writer, "::{level} {properties}::{message}")?;
            }
        }

        Ok(())
    }
}
