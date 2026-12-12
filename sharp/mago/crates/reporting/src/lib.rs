#![allow(clippy::pub_use, clippy::exhaustive_enums)]

//! Issue reporting and formatting for Mago.
//!
//! This crate provides functionality for reporting code issues identified by the linter and analyzer.
//! It includes support for multiple output formats, baseline filtering, and rich terminal output.
//!
//! # Core Types
//!
//! - [`Issue`]: Represents a single code issue with severity level, annotations, and optional fixes
//! - [`IssueCollection`]: A collection of issues with filtering and sorting capabilities
//! - [`reporter::Reporter`]: Handles formatting and outputting issues in various formats
//! - [`baseline::Baseline`]: Manages baseline files to filter out known issues

use std::cmp::Ordering;
use std::iter::Once;
use std::str::FromStr;

use mago_hash::HashMap;
use mago_hash::HashMapExt;
use regex::Regex;
use schemars::JsonSchema;
use strum::Display;
use strum::VariantNames;

use mago_database::GlobSettings;
use mago_database::file::FileId;
use mago_database::matcher::ExclusionMatcher;
use mago_span::Span;
use mago_text_edit::TextEdit;

#[cfg(feature = "renderers")]
mod formatter;
#[cfg(all(feature = "serde", feature = "renderers"))]
mod internal;

pub mod baseline;
#[cfg(feature = "renderers")]
pub mod color;
#[cfg(feature = "renderers")]
pub mod error;
#[cfg(feature = "renderers")]
pub mod output;
#[cfg(feature = "renderers")]
pub mod reporter;

#[cfg(feature = "renderers")]
pub use color::ColorChoice;
#[cfg(feature = "renderers")]
pub use formatter::ReportingFormat;
#[cfg(feature = "renderers")]
pub use formatter::utils::osc8_file_hyperlink;
#[cfg(feature = "renderers")]
pub use formatter::utils::osc8_hyperlink;
#[cfg(feature = "renderers")]
pub use output::ReportingTarget;

/// Represents an entry in the analyzer's `ignore` configuration.
///
/// One of three shapes:
///
/// * A plain code string ignored everywhere: `"code1"`.
/// * A code scoped to one or more paths/globs:
///   `{ code = "code2", in = ["tests/", "src/**/*.php"] }`.
/// * A regex pattern matched against the issue's textual content
///   (title, notes, help, and annotation messages), optionally narrowed
///   by `code` and/or `in`:
///   `{ pattern = "Symfony", code = "mixed-assignment" }`.
///
/// Path entries accept both plain directory/file prefixes (e.g. `"tests/"`,
/// `"src/Legacy.php"`) and glob patterns (e.g. `"src/**/*.php"`); entries
/// containing any of `*`, `?`, `[`, `{` are matched with [`ExclusionMatcher`].
///
/// The `pattern` field is a [bare Rust regex](https://docs.rs/regex/) — use
/// `(?i)` for case-insensitive matching. No surrounding delimiters.
#[derive(Debug, Clone, PartialEq, Eq, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(untagged))]
pub enum IgnoreEntry {
    /// Ignore a code everywhere: `"code1"`
    Code(String),
    /// Ignore by regex against issue text, with optional code and path scoping:
    /// `{ pattern = "Symfony", code = "mixed-assignment", in = ["src/Bridge/"] }`.
    Pattern {
        /// A bare regex tested against the issue's title, annotation messages,
        /// notes, and help message, in that order. First match short-circuits.
        /// The most instance-specific text is searched first (title,
        /// annotations); notes and help are tested last because they are
        /// typically templated per rule.
        pattern: String,
        /// Optional code to narrow the match. When set, only issues with this
        /// code are tested against the pattern.
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        code: Option<String>,
        /// Optional paths/globs to narrow the match.
        #[cfg_attr(
            feature = "serde",
            serde(
                rename = "in",
                default,
                skip_serializing_if = "Option::is_none",
                deserialize_with = "opt_one_or_many"
            )
        )]
        paths: Option<Vec<String>>,
    },
    /// Ignore a code in specific paths or glob patterns:
    /// `{ code = "code2", in = ["tests/", "src/**/*.php"] }`
    Scoped {
        code: String,
        #[cfg_attr(feature = "serde", serde(rename = "in", deserialize_with = "one_or_many"))]
        paths: Vec<String>,
    },
}

#[cfg(feature = "serde")]
fn one_or_many<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[cfg_attr(feature = "serde", derive(serde::Deserialize))]
    #[cfg_attr(feature = "serde", serde(untagged))]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }

    match <OneOrMany as serde::Deserialize>::deserialize(deserializer)? {
        OneOrMany::One(s) => Ok(vec![s]),
        OneOrMany::Many(v) => Ok(v),
    }
}

#[cfg(feature = "serde")]
fn opt_one_or_many<'de, D>(deserializer: D) -> Result<Option<Vec<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(one_or_many(deserializer)?))
}

/// Pre-compiled ignore entries ready for use by [`IssueCollection::filter_out_ignored`].
///
/// Build once per analysis (regex compilation and glob building are non-trivial),
/// then reuse across watch-mode rebuilds and LSP analyses. Entries with invalid
/// regex or invalid glob patterns are logged and skipped — a bad config line
/// silently drops that entry rather than crashing the run.
#[derive(Debug, Default)]
pub struct CompiledIgnoreSet {
    entries: Vec<CompiledIgnoreEntry>,
}

#[derive(Debug)]
enum CompiledIgnoreEntry {
    Code(String),
    Scoped { code: String, matcher: ExclusionMatcher<String> },
    Pattern { regex: Regex, code: Option<String>, matcher: Option<ExclusionMatcher<String>> },
}

/// Represents the kind of annotation associated with an issue.
#[derive(Debug, PartialEq, Eq, Ord, Copy, Clone, Hash, PartialOrd)]
#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
pub enum AnnotationKind {
    /// A primary annotation, typically highlighting the main source of the issue.
    Primary,
    /// A secondary annotation, providing additional context or related information.
    Secondary,
}

/// An annotation associated with an issue, providing additional context or highlighting specific code spans.
#[derive(Debug, PartialEq, Eq, Ord, Clone, Hash, PartialOrd)]
#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
pub struct Annotation {
    /// An optional message associated with the annotation.
    pub message: Option<String>,
    /// The kind of annotation.
    pub kind: AnnotationKind,
    /// The code span that the annotation refers to.
    pub span: Span,
}

/// Represents the severity level of an issue.
#[derive(Debug, PartialEq, Eq, Ord, Copy, Clone, Hash, PartialOrd, Display, VariantNames, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[strum(serialize_all = "lowercase")]
pub enum Level {
    /// A note, providing additional information or context.
    #[cfg_attr(feature = "serde", serde(alias = "note"))]
    Note,
    /// A help message, suggesting possible solutions or further actions.
    #[cfg_attr(feature = "serde", serde(alias = "help"))]
    Help,
    /// A warning, indicating a potential problem that may need attention.
    #[cfg_attr(feature = "serde", serde(alias = "warning", alias = "warn"))]
    Warning,
    /// An error, indicating a problem that prevents the code from functioning correctly.
    #[cfg_attr(feature = "serde", serde(alias = "error", alias = "err"))]
    Error,
}

impl FromStr for Level {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "note" => Ok(Self::Note),
            "help" => Ok(Self::Help),
            "warning" => Ok(Self::Warning),
            "error" => Ok(Self::Error),
            _ => Err(()),
        }
    }
}

type IssueEdits = Vec<TextEdit>;
type IssueEditBatches = Vec<(Option<String>, IssueEdits)>;

/// Represents an issue identified in the code.
#[derive(Debug, Clone, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Issue {
    /// The severity level of the issue.
    pub level: Level,
    /// An optional code associated with the issue.
    pub code: Option<String>,
    /// The main message describing the issue.
    pub message: String,
    /// Additional notes related to the issue.
    pub notes: Vec<String>,
    /// An optional help message suggesting possible solutions or further actions.
    pub help: Option<String>,
    /// An optional link to external resources for more information about the issue.
    pub link: Option<String>,
    /// Annotations associated with the issue, providing additional context or highlighting specific code spans.
    pub annotations: Vec<Annotation>,
    /// Text edits that can be applied to fix the issue, grouped by file.
    pub edits: HashMap<FileId, IssueEdits>,
    /// What a fix the issue's text edits can't make needs, as the full name of the class a `missing-extern` refusal
    /// names, which `mago fix` declares in the project's declarations file.
    pub data: Option<String>,
}

/// The code of [`Issue::unsuppressible_error`].
pub const UNSUPPRESSIBLE_ERROR: &str = "unsuppressible-error";

/// A collection of issues.
#[derive(Debug, Clone, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct IssueCollection {
    issues: Vec<Issue>,
}

impl AnnotationKind {
    /// Returns `true` if this annotation kind is primary.
    #[inline]
    #[must_use]
    pub const fn is_primary(&self) -> bool {
        matches!(self, AnnotationKind::Primary)
    }

    /// Returns `true` if this annotation kind is secondary.
    #[inline]
    #[must_use]
    pub const fn is_secondary(&self) -> bool {
        matches!(self, AnnotationKind::Secondary)
    }
}

impl CompiledIgnoreSet {
    /// Compiles the given ignore entries into a reusable matcher set.
    ///
    /// Bad regex/glob entries are reported via `tracing::error!` and skipped;
    /// the returned set still contains the valid entries.
    #[must_use]
    pub fn compile(entries: &[IgnoreEntry], glob: GlobSettings) -> Self {
        let mut compiled = Vec::with_capacity(entries.len());
        for entry in entries {
            match entry {
                IgnoreEntry::Code(code) => compiled.push(CompiledIgnoreEntry::Code(code.clone())),
                IgnoreEntry::Scoped { code, paths } => match ExclusionMatcher::compile(paths.iter().cloned(), glob) {
                    Ok(matcher) => compiled.push(CompiledIgnoreEntry::Scoped { code: code.clone(), matcher }),
                    Err(err) => {
                        tracing::error!("Failed to compile ignore patterns for `{code}`: {err}. Entry will be skipped.")
                    }
                },
                IgnoreEntry::Pattern { pattern, code, paths } => {
                    let regex = match Regex::new(pattern) {
                        Ok(regex) => regex,
                        Err(err) => {
                            tracing::error!(
                                "Failed to compile ignore regex `{pattern}`: {err}. Entry will be skipped."
                            );

                            continue;
                        }
                    };

                    let matcher = match paths {
                        Some(paths) => match ExclusionMatcher::compile(paths.iter().cloned(), glob) {
                            Ok(matcher) => Some(matcher),
                            Err(err) => {
                                tracing::error!(
                                    "Failed to compile ignore paths for regex `{pattern}`: {err}. Entry will be skipped."
                                );

                                continue;
                            }
                        },
                        None => None,
                    };

                    compiled.push(CompiledIgnoreEntry::Pattern { regex, code: code.clone(), matcher });
                }
            }
        }

        Self { entries: compiled }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    fn matches(&self, issue: &Issue, mut file_name: impl FnMut() -> Option<String>) -> bool {
        self.entries.iter().any(|entry| match entry {
            CompiledIgnoreEntry::Code(ignored_code) => issue.code.as_ref() == Some(ignored_code),
            CompiledIgnoreEntry::Scoped { code: ignored_code, matcher } => {
                issue.code.as_ref() == Some(ignored_code) && file_name().is_some_and(|name| matcher.is_match(&name))
            }
            CompiledIgnoreEntry::Pattern { regex, code: ignored_code, matcher } => {
                ignored_code.as_ref().is_none_or(|ignored_code| issue.code.as_ref() == Some(ignored_code))
                    && matcher.as_ref().is_none_or(|matcher| file_name().is_some_and(|name| matcher.is_match(&name)))
                    && issue_text_matches(issue, regex)
            }
        })
    }
}

impl Annotation {
    /// Creates a new annotation with the given kind and span.
    #[must_use]
    pub fn new(kind: AnnotationKind, span: Span) -> Self {
        Self { message: None, kind, span }
    }

    /// Creates a new primary annotation with the given span.
    #[must_use]
    pub fn primary(span: Span) -> Self {
        Self::new(AnnotationKind::Primary, span)
    }

    /// Creates a new secondary annotation with the given span.
    #[must_use]
    pub fn secondary(span: Span) -> Self {
        Self::new(AnnotationKind::Secondary, span)
    }

    /// Sets the message of this annotation.
    #[must_use]
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());

        self
    }

    /// Returns `true` if this annotation is a primary annotation.
    #[must_use]
    pub fn is_primary(&self) -> bool {
        self.kind == AnnotationKind::Primary
    }
}

impl Level {
    /// Downgrades the level to the next lower severity.
    ///
    /// This function maps levels to their less severe counterparts:
    ///
    /// - `Error` becomes `Warning`
    /// - `Warning` becomes `Help`
    /// - `Help` becomes `Note`
    /// - `Note` remains as `Note`
    #[must_use]
    pub fn downgrade(&self) -> Self {
        match self {
            Level::Error => Level::Warning,
            Level::Warning => Level::Help,
            Level::Help | Level::Note => Level::Note,
        }
    }
}

impl Issue {
    /// Creates a new issue with the given level and message.
    pub fn new(level: Level, message: impl Into<String>) -> Self {
        Self {
            level,
            code: None,
            message: message.into(),
            annotations: Vec::new(),
            notes: Vec::new(),
            help: None,
            link: None,
            edits: HashMap::default(),
            data: None,
        }
    }

    /// Creates a new error issue with the given message.
    pub fn error(message: impl Into<String>) -> Self {
        Self::new(Level::Error, message)
    }

    /// Creates a new warning issue with the given message.
    pub fn warning(message: impl Into<String>) -> Self {
        Self::new(Level::Warning, message)
    }

    /// Creates a new help issue with the given message.
    pub fn help(message: impl Into<String>) -> Self {
        Self::new(Level::Help, message)
    }

    /// Creates a new note issue with the given message.
    pub fn note(message: impl Into<String>) -> Self {
        Self::new(Level::Note, message)
    }

    /// Adds a code to this issue.
    #[must_use]
    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());

        self
    }

    /// Add an annotation to this issue.
    #[must_use]
    pub fn with_annotation(mut self, annotation: Annotation) -> Self {
        self.annotations.push(annotation);

        self
    }

    #[must_use]
    pub fn with_annotations(mut self, annotation: impl IntoIterator<Item = Annotation>) -> Self {
        self.annotations.extend(annotation);

        self
    }

    /// Returns the deterministic primary annotation for this issue.
    ///
    /// If multiple primary annotations exist, the one with the smallest span is returned.
    #[must_use]
    pub fn primary_annotation(&self) -> Option<&Annotation> {
        self.annotations.iter().filter(|annotation| annotation.is_primary()).min_by_key(|annotation| annotation.span)
    }

    /// Returns the deterministic primary span for this issue.
    #[must_use]
    pub fn primary_span(&self) -> Option<Span> {
        self.primary_annotation().map(|annotation| annotation.span)
    }

    /// Returns `true` when a suppression may hide this issue in the file named `file_name`.
    ///
    /// This is the one place Mago decides it. The language's own error in a PHP# file keeps the file from running, so
    /// nothing hides it: not an analyzer `ignore` entry, not a baseline entry. Every other issue may be suppressed, an
    /// extension host's at any level, as a C# project's `.editorconfig` turns off an analyzer's error but never the
    /// compiler's, and ESLint's configuration turns off a rule set to error. A host's issue is the one whose code names
    /// its host, `<host>/<rule>`, as ESLint names a plugin's rule.
    #[must_use]
    pub fn can_be_suppressed_in(&self, file_name: &[u8]) -> bool {
        self.level < Level::Error
            || !mago_database::markup::is_sharp_name(file_name)
            || self.code.as_deref().is_some_and(|code| code.contains('/'))
    }

    /// The warning that a suppression targets one of the language's errors in a PHP# file, which it can't hide. The
    /// `annotations` point at the suppression and the error.
    #[must_use]
    pub fn unsuppressible_error(annotations: impl IntoIterator<Item = Annotation>) -> Self {
        Self::warning("An `ignore` entry or the baseline hides an extension host rule's error, never one of the language's errors.")
            .with_code(UNSUPPRESSIBLE_ERROR)
            .with_annotations(annotations)
            .with_help("Fix the error, then remove the suppression.")
    }

    /// Add a note to this issue.
    #[must_use]
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());

        self
    }

    /// Add a help message to this issue.
    ///
    /// This is useful for providing additional context to the user on how to resolve the issue.
    #[must_use]
    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());

        self
    }

    /// Add a link to this issue.
    #[must_use]
    pub fn with_link(mut self, link: impl Into<String>) -> Self {
        self.link = Some(link.into());

        self
    }

    /// Set what a fix this issue's text edits can't make needs.
    #[must_use]
    pub fn with_data(mut self, data: impl Into<String>) -> Self {
        self.data = Some(data.into());

        self
    }

    /// Add a single edit to this issue.
    #[must_use]
    pub fn with_edit(mut self, file_id: FileId, edit: TextEdit) -> Self {
        self.edits.entry(file_id).or_default().push(edit);

        self
    }

    /// Add multiple edits to this issue.
    #[must_use]
    pub fn with_file_edits(mut self, file_id: FileId, edits: IssueEdits) -> Self {
        if !edits.is_empty() {
            self.edits.entry(file_id).or_default().extend(edits);
        }

        self
    }

    /// Take the edits from this issue.
    #[must_use]
    pub fn take_edits(&mut self) -> HashMap<FileId, IssueEdits> {
        std::mem::replace(&mut self.edits, HashMap::new())
    }
}

impl IssueCollection {
    #[must_use]
    pub fn new() -> Self {
        Self { issues: Vec::new() }
    }

    pub fn from(issues: impl IntoIterator<Item = Issue>) -> Self {
        Self { issues: issues.into_iter().collect() }
    }

    pub fn push(&mut self, issue: Issue) {
        self.issues.push(issue);
    }

    pub fn extend(&mut self, issues: impl IntoIterator<Item = Issue>) {
        self.issues.extend(issues);
    }

    pub fn reserve(&mut self, additional: usize) {
        self.issues.reserve(additional);
    }

    pub fn shrink_to_fit(&mut self) {
        self.issues.shrink_to_fit();
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.issues.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.issues.len()
    }

    /// Filters the issues in the collection to only include those with a severity level
    /// lower than or equal to the given level.
    #[must_use]
    pub fn with_maximum_level(self, level: Level) -> Self {
        Self { issues: self.issues.into_iter().filter(|issue| issue.level <= level).collect() }
    }

    /// Filters the issues in the collection to only include those with a severity level
    ///  higher than or equal to the given level.
    #[must_use]
    pub fn with_minimum_level(self, level: Level) -> Self {
        Self { issues: self.issues.into_iter().filter(|issue| issue.level >= level).collect() }
    }

    /// Returns `true` if the collection contains any issues with a severity level
    ///  higher than or equal to the given level.
    #[must_use]
    pub fn has_minimum_level(&self, level: Level) -> bool {
        self.issues.iter().any(|issue| issue.level >= level)
    }

    /// Returns the number of issues in the collection with the given severity level.
    #[must_use]
    pub fn get_level_count(&self, level: Level) -> usize {
        self.issues.iter().filter(|issue| issue.level == level).count()
    }

    /// Returns the highest severity level of the issues in the collection.
    #[must_use]
    pub fn get_highest_level(&self) -> Option<Level> {
        self.issues.iter().map(|issue| issue.level).max()
    }

    /// Returns the lowest severity level of the issues in the collection.
    #[must_use]
    pub fn get_lowest_level(&self) -> Option<Level> {
        self.issues.iter().map(|issue| issue.level).min()
    }

    pub fn filter_out_ignored<F>(&mut self, set: &CompiledIgnoreSet, resolve_file_name: F)
    where
        F: Fn(FileId) -> Option<String>,
    {
        if set.is_empty() {
            return;
        }

        for issue in std::mem::take(&mut self.issues) {
            let mut cached_path: Option<Option<String>> = None;
            let mut resolve_path = || -> Option<String> {
                cached_path
                    .get_or_insert_with(|| issue.primary_span().and_then(|span| resolve_file_name(span.file_id)))
                    .clone()
            };

            if set.matches(&issue, &mut resolve_path) {
                if resolve_path().is_none_or(|name| issue.can_be_suppressed_in(name.as_bytes())) {
                    continue;
                }

                if let Some(span) = issue.primary_span() {
                    self.issues.push(Issue::unsuppressible_error([Annotation::primary(span)
                        .with_message("An analyzer `ignore` entry in the configuration matches this error.")]));
                }
            }

            self.issues.push(issue);
        }
    }

    pub fn filter_retain_codes(&mut self, retain_codes: &[String]) {
        self.issues.retain(|issue| if let Some(code) = &issue.code { retain_codes.contains(code) } else { false });
    }

    pub fn take_edits(&mut self) -> impl Iterator<Item = (FileId, IssueEdits)> + '_ {
        self.issues.iter_mut().flat_map(|issue| issue.take_edits().into_iter())
    }

    /// Filters the issues in the collection to only include those that have associated edits.
    #[must_use]
    pub fn with_edits(self) -> Self {
        Self { issues: self.issues.into_iter().filter(|issue| !issue.edits.is_empty()).collect() }
    }

    /// Sorts the issues in the collection.
    ///
    /// The issues are sorted by severity level in ascending order,
    /// then by code in ascending order, and finally by the primary annotation span.
    #[must_use]
    pub fn sorted(self) -> Self {
        let mut issues = self.issues;

        issues.sort_by(|a, b| match a.level.cmp(&b.level) {
            Ordering::Greater => Ordering::Greater,
            Ordering::Less => Ordering::Less,
            Ordering::Equal => match a.code.as_deref().cmp(&b.code.as_deref()) {
                Ordering::Less => Ordering::Less,
                Ordering::Greater => Ordering::Greater,
                Ordering::Equal => {
                    let a_span = a.primary_span();
                    let b_span = b.primary_span();

                    match (a_span, b_span) {
                        (Some(a_span), Some(b_span)) => a_span.cmp(&b_span),
                        (Some(_), None) => Ordering::Less,
                        (None, Some(_)) => Ordering::Greater,
                        (None, None) => Ordering::Equal,
                    }
                }
            },
        });

        Self { issues }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Issue> {
        self.issues.iter()
    }

    /// Converts the collection into a map of edit batches grouped by file.
    ///
    /// Each batch contains all edits from a single issue along with the rule code.
    /// All edits from an issue must be applied together as a batch to maintain code validity.
    ///
    /// Returns `HashMap<FileId, Vec<(Option<String>, IssueEdits)>>` where each tuple
    /// is (rule_code, edits_for_that_issue).
    #[must_use]
    pub fn to_edit_batches(self) -> HashMap<FileId, IssueEditBatches> {
        let mut result: HashMap<FileId, Vec<(Option<String>, IssueEdits)>> = HashMap::default();
        for issue in self.issues.into_iter().filter(|issue| !issue.edits.is_empty()) {
            let code = issue.code;
            for (file_id, edit_list) in issue.edits {
                result.entry(file_id).or_default().push((code.clone(), edit_list));
            }
        }

        result
    }
}

/// Returns `true` when any of the issue's textual fields matches the regex.
///
/// Tested in order: title, annotation messages, notes, help. The most
/// instance-specific fields are searched first; notes and help are last
/// because they are typically templated per rule.
fn issue_text_matches(issue: &Issue, regex: &Regex) -> bool {
    if regex.is_match(&issue.message) {
        return true;
    }

    if issue
        .annotations
        .iter()
        .any(|annotation| annotation.message.as_ref().is_some_and(|message| regex.is_match(message)))
    {
        return true;
    }

    if issue.notes.iter().any(|note| regex.is_match(note)) {
        return true;
    }

    issue.help.as_ref().is_some_and(|help| regex.is_match(help))
}

impl IntoIterator for IssueCollection {
    type Item = Issue;

    type IntoIter = std::vec::IntoIter<Issue>;

    fn into_iter(self) -> Self::IntoIter {
        self.issues.into_iter()
    }
}

impl<'collection> IntoIterator for &'collection IssueCollection {
    type Item = &'collection Issue;

    type IntoIter = std::slice::Iter<'collection, Issue>;

    fn into_iter(self) -> Self::IntoIter {
        self.issues.iter()
    }
}

impl Default for IssueCollection {
    fn default() -> Self {
        Self::new()
    }
}

impl IntoIterator for Issue {
    type Item = Issue;
    type IntoIter = Once<Issue>;

    fn into_iter(self) -> Self::IntoIter {
        std::iter::once(self)
    }
}

impl FromIterator<Issue> for IssueCollection {
    fn from_iter<T>(iter: T) -> Self
    where
        T: IntoIterator<Item = Issue>,
    {
        Self { issues: iter.into_iter().collect() }
    }
}
