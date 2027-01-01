//! The documents `Yaml` and `Toml` read into the value tree `Json.parse` reads, and write from a value's stored form.

use std::cell::RefCell;
use std::mem::ManuallyDrop;

use foldhash::HashMap;
use serde::Serialize;
use serde::Serializer;
use serde::ser::Error as _;
use serde::ser::SerializeMap;
use serde::ser::SerializeSeq;
use sharp_yaml::Node;
use sharp_yaml::Value;
use toml::de::DeTable;
use toml::de::DeValue;

use crate::json;
use crate::json::JsonError;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::names::Words;
use crate::parse;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::Slot;
use crate::value::Text;

thread_local! {
    /// Why the last `sharp_yaml_decode` or `sharp_toml_decode` of the thread read no document.
    static UNREAD: RefCell<Option<String>> = const { RefCell::new(None) };
}

type Taken = ManuallyDrop<Text>;

/// `Internal.yamlDecode`: what `Yaml.parse` reads of `yaml`, or null on text that is no YAML, which
/// [`sharp_document_error`] then says.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_yaml_decode(yaml: Taken) -> Words {
    decoded(yaml_tree(&yaml))
}

/// `Internal.tomlDecode`: as [`sharp_yaml_decode`].
#[unsafe(no_mangle)]
pub extern "C" fn sharp_toml_decode(toml: Taken) -> Words {
    decoded(toml_tree(&toml))
}

/// Whether the thread's last decode read no document.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_document_failed() -> bool {
    UNREAD.with_borrow(Option::is_some)
}

/// Why it read none, at its line and column.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_document_error() -> Text {
    Text::new(UNREAD.take().unwrap_or_default().into_bytes())
}

/// `Internal.yamlPlaced`: each problem of `fields` under the line and column of `yaml` its path stands at.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_yaml_placed(yaml: Taken, fields: ManuallyDrop<Keyed>) -> Keyed {
    placed(yaml_tree(&yaml), &fields)
}

/// `Internal.tomlPlaced`: as [`sharp_yaml_placed`].
#[unsafe(no_mangle)]
pub extern "C" fn sharp_toml_placed(toml: Taken, fields: ManuallyDrop<Keyed>) -> Keyed {
    placed(toml_tree(&toml), &fields)
}

/// `Internal.yamlEncode`: the YAML of the stored form of `value`, or none where it has none, which
/// `sharp_json_error` then says.
///
/// # Safety
///
/// `value` points at a value of any type as compiled code holds it, which keeps its holder.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_yaml_encode(value: *const Slot) -> Option<Text> {
    // SAFETY: the caller's contract above.
    let value = Mixed::of_slot(unsafe { &*value });

    encoded(&value, |stored| {
        serde_saphyr::to_string(&Stored { value: stored, toml: false }).map_err(|_| JsonError::UnsupportedType)
    })
}

/// `Internal.tomlEncode`: as [`sharp_yaml_encode`].
///
/// # Safety
///
/// As [`sharp_yaml_encode`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_toml_encode(value: *const Slot) -> Option<Text> {
    // SAFETY: the caller's contract above.
    let value = Mixed::of_slot(unsafe { &*value });

    encoded(&value, |stored| {
        if !matches!(stored, Mixed::Map(_) | Mixed::Array(_)) {
            return Err(JsonError::Document("Toml.encode writes a table, and this value is stored as none"));
        }
        toml::to_string(&Stored { value: stored, toml: true })
            .map_err(|_| JsonError::Document("TOML can't hold this value: a list in it may hold a null"))
    })
}

fn encoded(value: &Mixed, write: impl FnOnce(&Mixed) -> Result<String, JsonError>) -> Option<Text> {
    match json::json_stored(value).and_then(|stored| write(&stored)) {
        Ok(text) => Some(Text::new(text.into_bytes())),
        Err(error) => {
            crate::builtin::text::json_failed(error);

            None
        }
    }
}

fn decoded(tree: Result<Node, String>) -> Words {
    let (read, problem) = match tree {
        Ok(tree) => (mixed(tree), None),
        Err(problem) => (Mixed::Null, Some(problem)),
    };
    UNREAD.set(problem);

    Words::new(read)
}

fn utf8(text: &[u8]) -> Result<&str, String> {
    std::str::from_utf8(text).map_err(|error| {
        let (line, column) = Lines::of(&text[..error.valid_up_to()]).at(error.valid_up_to());

        format!("{line}:{column}: a byte that is no UTF-8")
    })
}

fn yaml_tree(text: &[u8]) -> Result<Node, String> {
    sharp_yaml::read(utf8(text)?).map_err(|error| error.to_string())
}

fn toml_tree(text: &[u8]) -> Result<Node, String> {
    let text = utf8(text)?;
    let lines = Lines::of(text.as_bytes());
    let table = DeTable::parse(text).map_err(|error| {
        let (line, column) = lines.at(error.span().map_or(0, |span| span.start));

        format!("{line}:{column}: {}", error.message())
    })?;

    lines.table(table.into_inner(), 0)
}

/// Where each line of a text starts.
struct Lines<'text> {
    text: &'text [u8],
    starts: Vec<usize>,
}

impl<'text> Lines<'text> {
    fn of(text: &'text [u8]) -> Self {
        let after = text.iter().enumerate().filter(|&(_, &byte)| byte == b'\n').map(|(at, _)| at + 1);

        Self { text, starts: std::iter::once(0).chain(after).collect() }
    }

    /// The line and column of the byte at `at`, each counted from 1, the column in characters.
    fn at(&self, at: usize) -> (usize, usize) {
        let line = self.starts.partition_point(|&start| start <= at);
        let start = self.starts.get(line.saturating_sub(1)).copied().unwrap_or_default();
        let held = self.text.get(start..at).unwrap_or_default();
        let characters = held.iter().filter(|&&byte| byte & 0xC0 != 0x80).count();

        (line, characters + 1)
    }

    fn node(&self, at: usize, value: Value) -> Node {
        let (line, column) = self.at(at);

        Node { value, line, column }
    }

    /// The table as a map, its keys in the order the text writes them.
    fn table(&self, table: DeTable<'_>, at: usize) -> Result<Node, String> {
        let mut entries: Vec<_> = table.into_iter().collect();
        entries.sort_by_key(|(key, _)| key.span().start);
        let entries = entries.into_iter().map(|(key, value)| {
            let start = value.span().start;
            let key = self.node(key.span().start, Value::Text(key.into_inner().into_owned()));

            Ok((key, self.value(value.into_inner(), start)?))
        });

        Ok(self.node(at, Value::Map(entries.collect::<Result<_, String>>()?)))
    }

    fn value(&self, value: DeValue<'_>, at: usize) -> Result<Node, String> {
        let refused = |problem: &str| {
            let (line, column) = self.at(at);

            format!("{line}:{column}: {problem}")
        };
        let value = match value {
            DeValue::String(text) => Value::Text(text.into_owned()),
            DeValue::Integer(number) => Value::Int(
                i64::from_str_radix(number.as_str(), number.radix())
                    .map_err(|_| refused("a whole number that `int` can't hold"))?,
            ),
            DeValue::Float(number) => {
                Value::Float(number.as_str().parse().map_err(|_| refused("a number that `float` can't hold"))?)
            }
            DeValue::Boolean(value) => Value::Bool(value),
            DeValue::Datetime(mut moment) => {
                // TOML leaves a time's seconds out, and RFC 3339 writes them.
                if let Some(time) = &mut moment.time {
                    time.second.get_or_insert(0);
                }

                Value::Text(moment.to_string())
            }
            DeValue::Array(values) => {
                let values = values.into_iter().map(|value| {
                    let start = value.span().start;

                    self.value(value.into_inner(), start)
                });

                Value::List(values.collect::<Result<_, String>>()?)
            }
            DeValue::Table(table) => return self.table(table, at),
        };

        Ok(self.node(at, value))
    }
}

/// The tree as `Json.parse` reads one: an array for a list or a map, and an empty `Map` for an empty map.
fn mixed(node: Node) -> Mixed {
    match node.value {
        Value::Null => Mixed::Null,
        Value::Bool(value) => Mixed::Bool(value),
        Value::Int(value) => Mixed::Int(value),
        Value::Float(value) => Mixed::Float(value),
        Value::Text(value) => Mixed::String(Text::new(value.into_bytes())),
        Value::List(values) => {
            let mut array = Array::new();
            for value in values {
                array.push(mixed(value));
            }

            Mixed::Array(array)
        }
        Value::Map(entries) if entries.is_empty() => Mixed::Map(Keyed::of_mixed()),
        Value::Map(entries) => {
            let mut array = Array::new();
            for (key, value) in entries {
                let key = match key.value {
                    Value::Int(number) => Key::Word(number),
                    Value::Text(text) => key_of(&Text::new(text.into_bytes())),
                    _ => continue,
                };
                array.insert(key, mixed(value));
            }

            Mixed::Array(array)
        }
    }
}

/// Each problem of `fields` under "line:column" and its path, at the nearest value of `tree` the path leads to.
fn placed(tree: Result<Node, String>, fields: &Keyed) -> Keyed {
    let mut places = HashMap::default();
    if let Ok(tree) = &tree {
        place(tree, &mut String::new(), &mut places);
    }
    let mut problems = Keyed::new(true);
    parse::add(&mut problems, fields, |path, problem| {
        let mut held = std::str::from_utf8(path).unwrap_or_default();
        let (line, column) = loop {
            if let Some(&at) = places.get(held) {
                break at;
            }
            match held.rfind(['.', '[']) {
                Some(cut) => held = &held[..cut],
                None if held.is_empty() => break (1, 1),
                None => held = "",
            }
        };
        let mut key = format!("{line}:{column}").into_bytes();
        if !path.is_empty() {
            key.extend_from_slice(b": ");
            key.extend_from_slice(path);
        }

        Some((key, problem.to_vec()))
    });

    problems
}

/// The line and column of each value, under each path a `parse` names it by.
fn place(node: &Node, path: &mut String, places: &mut HashMap<String, (usize, usize)>) {
    places.insert(path.clone(), (node.line, node.column));
    let length = path.len();
    match &node.value {
        Value::List(values) => {
            for (position, value) in values.iter().enumerate() {
                path.extend(["[", &position.to_string(), "]"]);
                place(value, path, places);
                path.truncate(length);
            }
        }
        Value::Map(entries) => {
            for (key, value) in entries {
                let key = match &key.value {
                    Value::Int(number) => number.to_string(),
                    Value::Text(text) => text.clone(),
                    _ => continue,
                };
                // A class names a property as `a.key`, and a `Map` names an entry as `a["key"]`.
                path.extend(["[\"", &key, "\"]"]);
                place(value, path, places);
                path.truncate(length);
                if !path.is_empty() {
                    path.push('.');
                }
                path.push_str(&key);
                place(value, path, places);
                path.truncate(length);
            }
        }
        _ => {}
    }
}

/// A stored form as a writer reads it. TOML writes every key as text, and leaves a null entry out.
struct Stored<'value> {
    value: &'value Mixed,
    toml: bool,
}

impl Serialize for Stored<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let toml = self.toml;
        match self.value {
            Mixed::Null => serializer.serialize_unit(),
            Mixed::Bool(value) => serializer.serialize_bool(*value),
            Mixed::Int(value) => serializer.serialize_i64(*value),
            Mixed::Float(value) => serializer.serialize_f64(*value),
            Mixed::String(value) => {
                serializer.serialize_str(std::str::from_utf8(value).map_err(|_| S::Error::custom("no UTF-8"))?)
            }
            Mixed::Array(array) if array.entries().enumerate().all(|(at, (key, _))| *key == Key::Word(at as i64)) => {
                let mut list = serializer.serialize_seq(Some(array.len()))?;
                for (_, value) in array.iter() {
                    list.serialize_element(&Stored { value: &value, toml })?;
                }

                list.end()
            }
            Mixed::Array(array) => entries(serializer, toml, array.iter()),
            Mixed::Map(table) => {
                entries(serializer, toml, table.iter().map(|(key, slot)| (key.clone(), Mixed::of_slot(slot))))
            }
            _ => Err(S::Error::custom("no stored form")),
        }
    }
}

fn entries<S>(serializer: S, toml: bool, entries: impl Iterator<Item = (Key, Mixed)>) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let mut map = serializer.serialize_map(None)?;
    for (key, value) in entries {
        if toml && matches!(value, Mixed::Null) {
            continue;
        }
        let value = Stored { value: &value, toml };
        match &key {
            Key::Word(number) if !toml => map.serialize_entry(number, &value)?,
            Key::Word(number) => map.serialize_entry(&number.to_string(), &value)?,
            Key::Text(text) => {
                let text = std::str::from_utf8(text).map_err(|_| S::Error::custom("no UTF-8"))?;
                map.serialize_entry(text, &value)?;
            }
            Key::Object(_) => return Err(S::Error::custom("an object as a key")),
        }
    }

    map.end()
}
