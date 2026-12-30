//! Reads one YAML 1.2 document with its core schema, as a tree that knows where each node stands, and writes
//! `sharp.lock`.

use std::borrow::Cow;

use mago_hash::HashMap;
use mago_hash::HashSet;
use saphyr_parser::Event;
use saphyr_parser::Marker;
use saphyr_parser::Parser;
use saphyr_parser::ScalarStyle;
use saphyr_parser::Span;
use saphyr_parser::Tag;
use serde::Serialize;
use serde::Serializer;
use serde_json::Value as Json;

/// How deep a document nests at most.
const DEPTH: usize = 512;
/// How many values a document holds at most, each alias counted as what it stands for.
const VALUES: usize = 10_000_000;
/// How many keys a map is scanned for before a set of them is built.
const SCANNED: usize = 8;

/// A value of a document, at the line and column its text starts on, both counted from 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub value: Value,
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    List(Vec<Node>),
    /// Each key, which is an [`Value::Int`] or a [`Value::Text`], with its value, as written.
    Map(Vec<(Node, Node)>),
}

/// Why a text is no document, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub line: usize,
    pub column: usize,
    pub problem: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}:{}: {}", self.line, self.column, self.problem)
    }
}

impl std::error::Error for Refusal {}

impl Serialize for Node {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match &self.value {
            Value::Null => serializer.serialize_unit(),
            Value::Bool(value) => serializer.serialize_bool(*value),
            Value::Int(value) => serializer.serialize_i64(*value),
            Value::Float(value) => serializer.serialize_f64(*value),
            Value::Text(value) => serializer.serialize_str(value),
            Value::List(values) => serializer.collect_seq(values),
            Value::Map(entries) => serializer.collect_map(entries.iter().map(|(key, value)| (key, value))),
        }
    }
}

/// Reads the one document `text` holds. A text with no document holds null.
///
/// # Errors
///
/// When the text is no YAML 1.2, holds a second document, a tag outside the core schema, a key that is a list or a
/// map, or a key twice.
pub fn read(text: &str) -> Result<Node, Refusal> {
    let mut reader = Reader { events: Parser::new_from_str(text), anchors: HashMap::default(), values: 0 };
    let mut document = None;
    loop {
        match reader.next()? {
            (Event::StreamEnd, _) => break,
            (Event::DocumentStart(_), span) => {
                if document.is_some() {
                    return Err(at(span.start, "a second document starts here, and one is read"));
                }
                let first = reader.next()?;
                document = Some(reader.node(first, 0)?);
            }
            _ => {}
        }
    }

    Ok(document.unwrap_or(Node { value: Value::Null, line: 1, column: 1 }))
}

fn at(mark: Marker, problem: impl Into<String>) -> Refusal {
    Refusal { line: mark.line(), column: mark.col() + 1, problem: problem.into() }
}

struct Reader<'text> {
    events: Parser<'text, saphyr_parser::StrInput<'text>>,
    /// Each anchored node, with how many values it holds.
    anchors: HashMap<usize, (Node, usize)>,
    values: usize,
}

impl<'text> Reader<'text> {
    fn next(&mut self) -> Result<(Event<'text>, Span), Refusal> {
        match self.events.next() {
            Some(Ok(event)) => Ok(event),
            Some(Err(error)) => Err(at(*error.marker(), error.info())),
            None => Err(Refusal { line: 1, column: 1, problem: "the document ends early".to_owned() }),
        }
    }

    fn counted(&mut self, values: usize, mark: Marker) -> Result<(), Refusal> {
        self.values = self.values.saturating_add(values);
        if self.values > VALUES {
            return Err(at(mark, format!("the document holds more than {VALUES} values, its aliases included")));
        }

        Ok(())
    }

    /// The node that starts with `event`.
    fn node(&mut self, (event, span): (Event<'text>, Span), depth: usize) -> Result<Node, Refusal> {
        let mark = span.start;
        if depth > DEPTH {
            return Err(at(mark, format!("the document nests deeper than {DEPTH}")));
        }
        let before = self.values;
        self.counted(1, mark)?;
        let (value, anchor) = match event {
            Event::Alias(anchor) => {
                let Some((node, values)) = self.anchors.get(&anchor) else {
                    return Err(at(mark, "an alias stands inside the value it names"));
                };
                let (node, values) = (node.clone(), *values);
                self.counted(values - 1, mark)?;

                return Ok(node);
            }
            Event::Scalar(text, style, anchor, tag) => (scalar(&text, style, tag.as_deref(), mark)?, anchor),
            Event::SequenceStart(anchor, tag) => {
                collection(tag.as_deref(), "seq", mark)?;
                let mut values = Vec::new();
                loop {
                    let next = self.next()?;
                    if matches!(next.0, Event::SequenceEnd) {
                        break;
                    }
                    values.push(self.node(next, depth + 1)?);
                }

                (Value::List(values), anchor)
            }
            Event::MappingStart(anchor, tag) => {
                collection(tag.as_deref(), "map", mark)?;
                let mut entries: Vec<(Node, Node)> = Vec::with_capacity(SCANNED);
                let mut keys = HashSet::default();
                loop {
                    let next = self.next()?;
                    if matches!(next.0, Event::MappingEnd) {
                        break;
                    }
                    let raw = match &next.0 {
                        Event::Scalar(text, ..) => Some(text.clone()),
                        _ => None,
                    };
                    let mut key = self.node(next, depth + 1)?;
                    // A key is a whole number or text: any other scalar keeps the text written.
                    key.value = match (key.value, &raw) {
                        (value @ (Value::Int(_) | Value::Text(_)), _) => value,
                        (Value::List(_) | Value::Map(_), _) => {
                            return Err(Refusal {
                                line: key.line,
                                column: key.column,
                                problem: "a key that is a list or a map".to_owned(),
                            });
                        }
                        (_, Some(raw)) => Value::Text(raw.to_string()),
                        (_, None) => Value::Text(String::new()),
                    };
                    // A short map is scanned, so it costs no set of its keys.
                    let written = if entries.len() < SCANNED {
                        entries.iter().any(|(other, _)| same_key(&other.value, &key.value))
                    } else {
                        if keys.is_empty() {
                            keys.extend(entries.iter().map(|(other, _)| name(&other.value).into_owned()));
                        }
                        !keys.insert(name(&key.value).into_owned())
                    };
                    if written {
                        return Err(Refusal {
                            line: key.line,
                            column: key.column,
                            problem: format!("the key '{}' is written twice", name(&key.value)),
                        });
                    }
                    let next = self.next()?;
                    entries.push((key, self.node(next, depth + 1)?));
                }

                (Value::Map(entries), anchor)
            }
            _ => return Err(at(mark, "a value is missing")),
        };
        let node = Node { value, line: mark.line(), column: mark.col() + 1 };
        // Anchor 0 is no anchor.
        if anchor != 0 {
            self.anchors.insert(anchor, (node.clone(), self.values - before));
        }

        Ok(node)
    }
}

/// Writes `value` as a block document, each map's keys in the order it holds them. A string is plain where it reads
/// back as itself, and single-quoted where it wouldn't.
#[must_use]
pub fn write(value: &Json) -> String {
    let mut text = String::new();
    match value {
        Json::Object(entries) if !entries.is_empty() => write_map(&mut text, entries, 0, false),
        Json::Array(values) if !values.is_empty() => write_list(&mut text, values, 0, false),
        _ => {
            text.push_str(&inline(value));
            text.push('\n');
        }
    }

    text
}

/// The entries of a map, each on its line at `indent`, the first one behind a list's dash when `dashed`.
fn write_map(text: &mut String, entries: &serde_json::Map<String, Json>, indent: usize, dashed: bool) {
    for (at, (key, value)) in entries.iter().enumerate() {
        if at > 0 || !dashed {
            text.extend(std::iter::repeat_n(' ', indent));
        }
        text.push_str(&quoted(key));
        text.push(':');
        match value {
            Json::Object(inner) if !inner.is_empty() => {
                text.push('\n');
                write_map(text, inner, indent + 2, false);
            }
            // A list under a key stands at the key's own indent.
            Json::Array(values) if !values.is_empty() => {
                text.push('\n');
                write_list(text, values, indent, false);
            }
            _ => {
                text.push(' ');
                text.push_str(&inline(value));
                text.push('\n');
            }
        }
    }
}

fn write_list(text: &mut String, values: &[Json], indent: usize, dashed: bool) {
    for (at, value) in values.iter().enumerate() {
        if at > 0 || !dashed {
            text.extend(std::iter::repeat_n(' ', indent));
        }
        text.push_str("- ");
        match value {
            Json::Object(entries) if !entries.is_empty() => write_map(text, entries, indent + 2, true),
            Json::Array(inner) if !inner.is_empty() => write_list(text, inner, indent + 2, true),
            _ => {
                text.push_str(&inline(value));
                text.push('\n');
            }
        }
    }
}

/// A value that stands on its line: a scalar, or an empty list or map.
fn inline(value: &Json) -> Cow<'_, str> {
    match value {
        Json::String(text) => quoted(text),
        other => Cow::Owned(other.to_string()),
    }
}

fn quoted(text: &str) -> Cow<'_, str> {
    // JSON's escapes are those of a double-quoted YAML scalar.
    if text.chars().any(char::is_control) {
        return Cow::Owned(Json::from(text).to_string());
    }
    if is_plain(text) {
        return Cow::Borrowed(text);
    }

    Cow::Owned(format!("'{}'", text.replace('\'', "''")))
}

/// Whether `text`, written as it is in a block, reads back as this string.
fn is_plain(text: &str) -> bool {
    let mut characters = text.chars();
    let first = characters.next();
    let second = characters.next();
    let indicated = match first {
        Some('#' | ',' | '[' | ']' | '{' | '}' | '&' | '*' | '!' | '|' | '>' | '\'' | '"' | '%' | '@' | '`') => true,
        Some('?' | ':' | '-') => second.is_none_or(|next| next == ' '),
        Some(_) => false,
        None => true,
    };
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    // A signed `0x`, `0o` or `0b` number, and `0b` alone, are whole numbers to a YAML 1.1 reader, so they are quoted.
    let radix = [("0x", 16), ("0o", 8), ("0b", 2)].into_iter().any(|(prefix, radix)| {
        unsigned.strip_prefix(prefix).is_some_and(|rest| !rest.is_empty() && rest.chars().all(|d| d.is_digit(radix)))
    });

    !indicated
        && !text.starts_with(' ')
        && !text.ends_with([' ', ':'])
        && !text.starts_with("---")
        && !text.starts_with("...")
        && !text.contains(": ")
        && !text.contains(" #")
        && !radix
        && matches!(plain(text), Value::Text(_))
}

/// The text a key stands under: a whole number's digits are the same key as the text of them.
fn name(key: &Value) -> Cow<'_, str> {
    match key {
        Value::Int(number) => Cow::Owned(number.to_string()),
        Value::Text(text) => Cow::Borrowed(text),
        _ => Cow::Borrowed(""),
    }
}

fn same_key(one: &Value, other: &Value) -> bool {
    match (one, other) {
        (Value::Text(one), Value::Text(other)) => one == other,
        (Value::Int(one), Value::Int(other)) => one == other,
        _ => name(one) == name(other),
    }
}

/// The name of a tag of the core schema, or `None` for the non-specific `!`.
fn core(tag: &Tag, mark: Marker) -> Result<Option<&str>, Refusal> {
    if tag.handle.is_empty() && tag.suffix == "!" {
        return Ok(None);
    }
    let name = match tag.handle.as_str() {
        "tag:yaml.org,2002:" => Some(tag.suffix.as_str()),
        "" => tag.suffix.strip_prefix("tag:yaml.org,2002:"),
        _ => None,
    };
    match name {
        Some(name @ ("null" | "bool" | "int" | "float" | "str" | "seq" | "map")) => Ok(Some(name)),
        _ => Err(at(mark, format!("the tag '{}{}' is outside YAML 1.2's core schema", tag.handle, tag.suffix))),
    }
}

fn collection(tag: Option<&Tag>, kind: &str, mark: Marker) -> Result<(), Refusal> {
    match tag.map(|tag| core(tag, mark)).transpose()?.flatten() {
        Some(name) if name != kind => Err(at(mark, format!("a {kind} is tagged '!!{name}'"))),
        _ => Ok(()),
    }
}

/// What a scalar stands for: a plain one is read by the core schema, and a quoted or block one is text.
fn scalar(text: &str, style: ScalarStyle, tag: Option<&Tag>, mark: Marker) -> Result<Value, Refusal> {
    let Some(tag) = tag else {
        return Ok(match style {
            ScalarStyle::Plain => plain(text),
            _ => Value::Text(text.to_owned()),
        });
    };
    let Some(name) = core(tag, mark)? else {
        return Ok(Value::Text(text.to_owned()));
    };
    let value = match (name, plain(text)) {
        ("str", _) => Some(Value::Text(text.to_owned())),
        ("null", value @ Value::Null) => Some(value),
        ("bool", value @ Value::Bool(_)) => Some(value),
        ("int", value @ Value::Int(_)) => Some(value),
        ("float", value @ Value::Float(_)) => Some(value),
        ("float", Value::Int(number)) => Some(Value::Float(number as f64)),
        _ => None,
    };

    value.ok_or_else(|| at(mark, format!("'{text}' is no {name}")))
}

/// A plain scalar by YAML 1.2's core schema.
fn plain(text: &str) -> Value {
    match text {
        "" | "~" | "null" | "Null" | "NULL" => Value::Null,
        "true" | "True" | "TRUE" => Value::Bool(true),
        "false" | "False" | "FALSE" => Value::Bool(false),
        ".nan" | ".NaN" | ".NAN" => Value::Float(f64::NAN),
        ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" => Value::Float(f64::INFINITY),
        "-.inf" | "-.Inf" | "-.INF" => Value::Float(f64::NEG_INFINITY),
        _ => number(text).unwrap_or_else(|| Value::Text(text.to_owned())),
    }
}

/// A whole number in base 10, 8 or 16, or a float. A whole number past `int` reads as a float, as JSON's does.
fn number(text: &str) -> Option<Value> {
    if !text.starts_with(|first: char| first.is_ascii_digit() || matches!(first, '+' | '-' | '.')) {
        return None;
    }
    let digits = |text: &str, radix| !text.is_empty() && text.chars().all(|digit| digit.is_digit(radix));
    for (prefix, radix) in [("0o", 8), ("0x", 16)] {
        if let Some(rest) = text.strip_prefix(prefix) {
            return digits(rest, radix).then(|| i64::from_str_radix(rest, radix).ok().map(Value::Int)).flatten();
        }
    }
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    if digits(unsigned, 10) {
        return text.parse().map(Value::Int).ok().or_else(|| text.parse().map(Value::Float).ok());
    }
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (unsigned, None),
    };
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (mantissa, None),
    };
    let sound_mantissa = match (digits(whole, 10), fraction) {
        (true, None) => true,
        (true, Some(fraction)) => fraction.is_empty() || digits(fraction, 10),
        (false, Some(fraction)) => whole.is_empty() && digits(fraction, 10),
        (false, None) => false,
    };
    let sound_exponent =
        exponent.is_none_or(|exponent| digits(exponent.strip_prefix(['-', '+']).unwrap_or(exponent), 10));

    (sound_mantissa && sound_exponent).then(|| text.parse().ok().map(Value::Float)).flatten()
}
