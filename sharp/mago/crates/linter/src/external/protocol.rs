//! The linter's messages to and from an extension host: each a list of engine values, one per field, that starts with
//! the protocol's name, `linter`, and the message kind.

use std::time::Duration;
use std::time::Instant;

use mago_database::file::File;
use mago_extension_api::RuleCalls;
use mago_extension_api::RuleTimes;
use mago_extension_api::Value;
use mago_extension_api::ValueReader;
use mago_extension_api::ValueWriter;
use mago_extension_api::source::SourceSnapshot;
use mago_extension_api::source::write_node_kind_values;
use mago_hash::HashSet;
use mago_hash::HashSetExt;
use mago_names::ResolvedNames;
use mago_php_version::PHPVersion;
use mago_reporting::Annotation;
use mago_reporting::AnnotationKind;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::Level;
use mago_span::Position;
use mago_span::Span;
use mago_syntax::cst::NodeKind;
use mago_syntax::cst::Program;
use mago_text_edit::Safety;
use mago_text_edit::TextEdit;
use mago_text_edit::TextRange;

use super::ExternalLintError;
use super::ExternalRule;

/// The name every linter message starts with, which the SDK routes it by.
const PROTOCOL: &[u8] = b"linter";
const DESCRIBE_REQUEST: u16 = 1;
const LINT_FILE_REQUEST: u16 = 2;
const DESCRIBE_RESPONSE: u16 = 0x8001;
const LINT_FILE_RESPONSE: u16 = 0x8002;
const MAXIMUM_EXTENSIONS: usize = 0x4000;
const MAXIMUM_EXTENSIONS_RULES: usize = 0x4000;
const MAXIMUM_TARGETS_PER_RULE: usize = 512;
const MAXIMUM_ISSUES_PER_FILE: usize = 1_000_000;
const MAXIMUM_ANNOTATIONS_PER_ISSUE: usize = 0x0001_0000;
const MAXIMUM_EDITS_PER_ISSUE: usize = 0x0001_0000;
const MAXIMUM_NOTES_PER_ISSUE: usize = 0x0001_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Registration {
    pub extensions: Vec<super::ExternalExtension>,
    pub rules: Vec<ExternalRule>,
    pub has_worker_reducer: bool,
}

#[derive(Debug)]
pub(super) struct LintRequest {
    pub payload: Vec<Value>,
    pub targets: usize,
    pub nodes: usize,
    pub names: usize,
    pub trivia: usize,
    pub snapshot_duration: Duration,
    pub serialization_duration: Duration,
}

pub(super) fn encode_describe_request(php_version: PHPVersion) -> Vec<Value> {
    let mut writer = message_writer(DESCRIBE_REQUEST);
    writer.write_u32(php_version.to_version_id());
    write_node_kind_values(&mut writer);

    writer.finish()
}

pub(super) fn decode_registration(payload: &[Value]) -> Result<Registration, ExternalLintError> {
    let mut reader = message_reader(payload, DESCRIBE_RESPONSE)?;
    let extension_count = reader.read_count("extensions", MAXIMUM_EXTENSIONS)?;
    if extension_count == 0 {
        return Err(protocol("worker registration contains no extensions"));
    }

    let mut extensions = Vec::with_capacity(extension_count);
    let mut rules = Vec::new();
    let mut identifiers = HashSet::with_capacity(extension_count);
    let mut codes = HashSet::new();
    let mut has_worker_reducer = false;
    for _ in 0..extension_count {
        let identifier = reader.read_string("extension identifier")?;
        let name = reader.read_string("extension name")?;
        let version = reader.read_string("extension version")?;
        has_worker_reducer |= reader.read_bool("worker reducer flag")?;
        if identifier.is_empty() {
            return Err(protocol("extension identifier cannot be empty"));
        }

        if name.is_empty() {
            return Err(protocol("extension name cannot be empty"));
        }

        if version.is_empty() {
            return Err(protocol(format!("extension `{identifier}` has an empty version")));
        }

        if !identifiers.insert(identifier.clone()) {
            return Err(protocol(format!("worker advertises extension `{identifier}` more than once")));
        }

        let rule_count = reader.read_count("rules", MAXIMUM_EXTENSIONS_RULES)?;
        let mut extension_rules = Vec::with_capacity(rule_count);
        for _ in 0..rule_count {
            let code = reader.read_string("rule code")?;
            let rule_name = reader.read_string("rule name")?;
            let description = reader.read_string("rule description")?;
            let default_level = read_level(&mut reader)?;
            let default_enabled = reader.read_bool("rule default-enabled flag")?;
            let target_count = reader.read_count("rule targets", MAXIMUM_TARGETS_PER_RULE)?;
            let mut targets = Vec::with_capacity(target_count);
            let mut unique_targets = HashSet::with_capacity(target_count);
            for _ in 0..target_count {
                let target_name = reader.read_str("node kind")?;
                let target = target_name
                    .parse::<NodeKind>()
                    .map_err(|_| protocol(format!("rule `{code}` targets unknown node kind `{target_name}`")))?;
                if !unique_targets.insert(target) {
                    return Err(protocol(format!("rule `{code}` lists node kind `{target_name}` more than once")));
                }

                targets.push(target);
            }

            if code.is_empty() {
                return Err(protocol("rule code cannot be empty"));
            }

            if rule_name.is_empty() {
                return Err(protocol(format!("rule `{code}` has an empty name")));
            }

            if description.is_empty() {
                return Err(protocol(format!("rule `{code}` has an empty description")));
            }

            if targets.is_empty() {
                return Err(protocol(format!("rule `{code}` has no target node kinds")));
            }

            if !codes.insert(code.clone()) {
                return Err(protocol(format!("worker advertises linter rule `{code}` more than once")));
            }

            extension_rules.push(ExternalRule {
                code,
                name: rule_name,
                description,
                default_level,
                default_enabled,
                targets,
            });
        }

        rules.extend(extension_rules.iter().cloned());
        extensions.push(super::ExternalExtension { identifier, name, version, rules: extension_rules });
    }

    reader.finish()?;
    Ok(Registration { extensions, rules, has_worker_reducer })
}

pub(super) fn encode_lint_request<'arena>(
    file: &File,
    program: &Program<'arena>,
    resolved_names: &ResolvedNames<'arena>,
    active_rules: &[u16],
    target_kinds: &[bool; NodeKind::COUNT],
    timed: bool,
    trace_enabled: bool,
) -> Result<Option<LintRequest>, ExternalLintError> {
    if file.contents().len() > u32::MAX as usize {
        return Err(ExternalLintError::FileTooLarge(file.contents().len()));
    }

    let snapshot_start = trace_enabled.then(Instant::now);
    let Some(snapshot) = SourceSnapshot::filtered(program, resolved_names, target_kinds)? else {
        return Ok(None);
    };
    let snapshot_duration = snapshot_start.map_or(Duration::ZERO, |start| start.elapsed());
    let serialization_start = trace_enabled.then(Instant::now);
    let target_count = snapshot.target_count();
    let node_count = snapshot.node_count();
    let name_count = snapshot.name_count();
    let trivia_count = snapshot.trivia_count();
    let mut writer = message_writer(LINT_FILE_REQUEST);
    writer.write_bool(timed);
    writer.write_bytes(file.name.as_ref())?;
    writer.write_bytes(file.contents())?;
    writer.write_u16(
        u16::try_from(active_rules.len()).map_err(|_| protocol("more than u16::MAX linter rules are active"))?,
    );
    for index in active_rules {
        writer.write_u16(*index);
    }
    snapshot.write_values_to(&mut writer)?;

    Ok(Some(LintRequest {
        payload: writer.finish(),
        targets: target_count,
        nodes: node_count,
        names: name_count,
        trivia: trivia_count,
        snapshot_duration,
        serialization_duration: serialization_start.map_or(Duration::ZERO, |start| start.elapsed()),
    }))
}

/// The issues a lint response reports, and how long each of its rules took.
pub(super) fn decode_lint_response(
    payload: &[Value],
    file: &File,
    rules: &[ExternalRule],
    active_rules: &[u16],
) -> Result<(IssueCollection, Vec<RuleCalls>), ExternalLintError> {
    let mut reader = message_reader(payload, LINT_FILE_RESPONSE)?;
    let issue_count = reader.read_count("issues", MAXIMUM_ISSUES_PER_FILE)?;
    let mut issues = IssueCollection::new();
    issues.reserve(issue_count);
    for _ in 0..issue_count {
        let rule_index = reader.read_u16("issue rule index")?;
        if !active_rules.contains(&rule_index) {
            return Err(protocol(format!("worker reported inactive rule index `{rule_index}`")));
        }

        let rule = rules
            .get(rule_index as usize)
            .ok_or_else(|| protocol(format!("worker reported unregistered rule index `{rule_index}`")))?;
        let code = &rule.code;
        let level = rule.default_level;
        let message = reader.read_string("issue message")?;
        if message.is_empty() {
            return Err(protocol(format!("rule `{code}` reported an empty issue message")));
        }

        let note_count = reader.read_count("issue notes", MAXIMUM_NOTES_PER_ISSUE)?;
        let mut notes = Vec::with_capacity(note_count);
        for _ in 0..note_count {
            notes.push(reader.read_string("issue note")?);
        }

        let help = reader.read_optional_string("issue help")?;
        let link = reader.read_optional_string("issue link")?;
        let annotation_count = reader.read_count("issue annotations", MAXIMUM_ANNOTATIONS_PER_ISSUE)?;
        let mut annotations = Vec::with_capacity(annotation_count);
        let mut has_primary = false;
        for _ in 0..annotation_count {
            let kind = read_annotation_kind(&mut reader)?;
            let start = reader.read_u32("annotation start")?;
            let end = reader.read_u32("annotation end")?;
            if start > end || end > file.size {
                return Err(protocol(format!(
                    "rule `{code}` reported invalid annotation span {start}..{end} for a {}-byte file",
                    file.size
                )));
            }

            has_primary |= kind == AnnotationKind::Primary;
            let mut annotation = Annotation::new(kind, Span::new(file.id, Position::new(start), Position::new(end)));
            if let Some(message) = reader.read_optional_string("annotation message")? {
                annotation = annotation.with_message(message);
            }

            annotations.push(annotation);
        }

        if !has_primary {
            return Err(protocol(format!("rule `{code}` reported an issue without a primary annotation")));
        }

        let edit_count = reader.read_count("issue edits", MAXIMUM_EDITS_PER_ISSUE)?;
        let mut edits = Vec::with_capacity(edit_count);
        for _ in 0..edit_count {
            let start = reader.read_u32("edit start")?;
            let end = reader.read_u32("edit end")?;
            if start > end || end > file.size {
                return Err(protocol(format!(
                    "rule `{code}` reported invalid edit range {start}..{end} for a {}-byte file",
                    file.size
                )));
            }

            let safety = read_safety(&mut reader, "edit safety")?;
            let new_text = reader.read_bytes("edit replacement")?.to_vec();
            edits.push(TextEdit::replace(TextRange::new(start, end), new_text).with_safety(safety));
        }

        let mut issue = Issue::new(level, message)
            .with_code(code.clone())
            .with_annotations(annotations)
            .with_file_edits(file.id, edits);
        issue.notes = notes;
        issue.help = help;
        issue.link = link;
        issues.push(issue);
    }

    let rule_times = RuleTimes::decode(&mut reader)?;
    reader.finish()?;
    Ok((issues, rule_times))
}

fn protocol(message: impl Into<String>) -> ExternalLintError {
    ExternalLintError::Protocol(message.into())
}

fn message_writer(kind: u16) -> ValueWriter {
    let mut writer = ValueWriter::new();
    writer.write_value(Value::String(PROTOCOL.to_vec()));
    writer.write_u16(kind);
    writer
}

fn message_reader(payload: &[Value], expected_kind: u16) -> Result<ValueReader<'_>, ExternalLintError> {
    let mut reader = ValueReader::new(payload);
    if reader.read_bytes("message protocol")? != PROTOCOL {
        return Err(protocol("the message is no linter message"));
    }

    let kind = reader.read_u16("message kind")?;
    if kind != expected_kind {
        return Err(protocol(format!("expected linter message kind {expected_kind}, received {kind}")));
    }

    Ok(reader)
}

fn read_level(reader: &mut ValueReader<'_>) -> Result<Level, ExternalLintError> {
    match reader.read_u8("severity level")? {
        1 => Ok(Level::Note),
        2 => Ok(Level::Help),
        3 => Ok(Level::Warning),
        4 => Ok(Level::Error),
        value => Err(protocol(format!("invalid severity level {value}"))),
    }
}

fn read_annotation_kind(reader: &mut ValueReader<'_>) -> Result<AnnotationKind, ExternalLintError> {
    match reader.read_u8("annotation kind")? {
        1 => Ok(AnnotationKind::Primary),
        2 => Ok(AnnotationKind::Secondary),
        value => Err(protocol(format!("invalid annotation kind {value}"))),
    }
}

fn read_safety(reader: &mut ValueReader<'_>, description: &'static str) -> Result<Safety, ExternalLintError> {
    match reader.read_u8(description)? {
        1 => Ok(Safety::Safe),
        2 => Ok(Safety::PotentiallyUnsafe),
        3 => Ok(Safety::Unsafe),
        value => Err(protocol(format!("invalid text edit safety {value}"))),
    }
}
