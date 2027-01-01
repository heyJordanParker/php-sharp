//! What `parse` reads: a value of any type into the type a shape names, as compiled code holds it, with each part that
//! doesn't fit under its path, spec section 10.

use std::mem::ManuallyDrop;

use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::number::float_text;
use crate::number::is_numeric;
use crate::number::numeric_prefix;
use crate::url::parse_str;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::List;
use crate::value::Reference;
use crate::value::Slot;
use crate::value::Text;
use crate::value::give_up;
use crate::value::no_object_key;

/// The bytes of a `string` a problem quotes.
const QUOTED: usize = 40;

/// Reads the value of any type at `value` into the type of the shape, as [`parse`] does.
///
/// It writes what it read to `out` when every part fits, and else gives `problems` what [`parse`] says.
///
/// # Safety
///
/// `value` points at a value of any type, `shape` at `length` bytes, `problems` holds none, and `out` at a slot that
/// holds nothing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_parse(
    value: *const Slot,
    shape: *const u8,
    length: usize,
    problems: &mut Option<Keyed>,
    out: *mut Slot,
) -> bool {
    // SAFETY: the caller's contract above.
    let shape = unsafe { std::slice::from_raw_parts(shape, length) };
    // SAFETY: the caller's contract above.
    let value = Mixed::of_slot(&unsafe { value.read() });
    match parse(&value, shape) {
        Ok(held) => {
            // SAFETY: the caller's contract above.
            unsafe { out.write(held) };
            true
        }
        Err(found) => {
            *problems = Some(found);
            false
        }
    }
}

/// Reads `value` into the type of the shape, as compiled code holds it.
///
/// A shape is one [`crate::any::sharp_box`] takes, of no object and no `Set` of other than `int`s or `string`s, whose
/// `Map`s have `string` or `int` keys, and whose `List`s hold no `T?`.
///
/// # Errors
///
/// Each part that doesn't fit the shape, under its path, as a `Map<string, string>`.
pub fn parse(value: &Mixed, shape: &[u8]) -> Result<Slot, Keyed> {
    let mut reader = Reader { problems: Keyed::new(true), failed: false };
    match reader.read(value, shape, "") {
        Some(held) if !reader.failed => Ok(held),
        held => {
            drop_held(held, shape);
            Err(reader.problems)
        }
    }
}

struct Reader {
    problems: Keyed,
    failed: bool,
}

impl Reader {
    /// The value of the shape that `value` builds, or none where a part of it doesn't fit.
    fn read(&mut self, value: &Mixed, shape: &[u8], path: &str) -> Option<Slot> {
        match shape {
            [b'?', held @ ..] => match (value, held) {
                (Mixed::Null, _) => Some([0, 0]),
                (_, [b'i' | b'f' | b'b']) => {
                    let [word, _] = self.named(value, held, shape, path)?;
                    Some([word, 1])
                }
                _ => self.named(value, held, shape, path),
            },
            _ => self.named(value, shape, shape, path),
        }
    }

    /// As [`Reader::read`], a value that doesn't fit at all being refused as the type of `named`.
    fn named(&mut self, value: &Mixed, shape: &[u8], named: &[u8], path: &str) -> Option<Slot> {
        let held = match (shape, value) {
            ([b'i'], Mixed::Int(int)) => Some([int.cast_unsigned(), 0]),
            ([b'f'], Mixed::Float(float)) => Some([float.to_bits(), 0]),
            #[allow(clippy::cast_precision_loss)]
            ([b'f'], Mixed::Int(int)) => Some([(*int as f64).to_bits(), 0]),
            ([b'b'], Mixed::Bool(bool)) => Some([u64::from(*bool), 0]),
            ([b's'], Mixed::String(text)) => Some([pointer(text.clone()), 0]),
            ([b'a'], value) => Some(value.clone().into_slot()),
            ([b'L', element @ ..], Mixed::Array(array)) => {
                let entries: Vec<(Key, Mixed)> = array.iter().collect();
                let listed = entries.iter().enumerate().all(|(at, (key, _))| i64::try_from(at) == Ok(word(key)));
                if !listed {
                    return self.refuse(value, named, path);
                }
                let elements = entries.iter().enumerate();
                let read: Vec<Option<Slot>> =
                    elements.map(|(at, (_, each))| self.read(each, element, &format!("{path}[{at}]"))).collect();

                list_of(read, element)
            }
            ([b'S', element @ ..], Mixed::Array(_) | Mixed::Set(_)) => {
                let entries: Vec<Mixed> = match value {
                    Mixed::Array(array) => array.iter().map(|(_, each)| each).collect(),
                    Mixed::Set(table) => table.iter().map(|(key, _)| of_key(&key)).collect(),
                    _ => Vec::new(),
                };
                let mut table = Keyed::new(false);
                for (at, each) in entries.iter().enumerate() {
                    match (self.read(each, element, &format!("{path}[{at}]")), each) {
                        (Some([word, _]), Mixed::Int(_)) => {
                            table.put(Key::Word(word.cast_signed()), [0, 0]);
                        }
                        (Some(held), Mixed::String(text)) => {
                            table.put(Key::Text(text.clone()), [0, 0]);
                            drop_held(Some(held), element);
                        }
                        _ => {}
                    }
                }

                Some([pointer(table), 0])
            }
            ([b'M', b's', element @ ..], Mixed::Array(_) | Mixed::Map(_)) => {
                let entries: Vec<(Key, Mixed)> = match value {
                    Mixed::Array(array) => array.iter().collect(),
                    Mixed::Map(table) => {
                        table.iter().map(|(key, slot)| (key.clone(), Mixed::of_slot(&[slot[0], slot[1]]))).collect()
                    }
                    _ => Vec::new(),
                };
                let mut table = if element == b"a" { Keyed::of_mixed() } else { Keyed::new(is_counted(element)) };
                for (key, each) in entries {
                    // PHP's array makes an `int` of a key of digits, which a JSON object's key is not. A `Map`'s own
                    // `int` key stays one.
                    let name = match &key {
                        Key::Text(text) => Some(text.clone()),
                        Key::Word(word) if matches!(value, Mixed::Array(_)) => {
                            Some(Text::new(word.to_string().into_bytes()))
                        }
                        Key::Word(word) => {
                            let at = format!("{path}[\"{word}\"]");
                            self.refuse(&Mixed::Int(*word), b"s", &at);
                            None
                        }
                        Key::Object(_) => no_object_key(),
                    };
                    let Some(name) = name else { continue };
                    let at = format!("{path}[\"{}\"]", String::from_utf8_lossy(&name));
                    if let Some(held) = self.read(&each, element, &at) {
                        table.put(Key::Text(name), held);
                    }
                }

                Some([pointer(table), 0])
            }
            ([b'M', b'i', element @ ..], Mixed::Array(_) | Mixed::Map(_)) => {
                let entries: Vec<(Key, Mixed)> = match value {
                    Mixed::Array(array) => array.iter().collect(),
                    Mixed::Map(table) => {
                        table.iter().map(|(key, slot)| (key.clone(), Mixed::of_slot(&[slot[0], slot[1]]))).collect()
                    }
                    _ => Vec::new(),
                };
                let mut table = if element == b"a" { Keyed::of_mixed() } else { Keyed::new(is_counted(element)) };
                for (key, each) in entries {
                    let at = match &key {
                        Key::Word(word) => format!("{path}[{word}]"),
                        Key::Text(name) => {
                            let at = format!("{path}[\"{}\"]", String::from_utf8_lossy(name));
                            // The value's own problem at the same path replaces the key's, as in PHP's engine.
                            self.refuse_key(&Mixed::String(name.clone()), &at);
                            at
                        }
                        Key::Object(_) => no_object_key(),
                    };
                    if let Some(held) = self.read(&each, element, &at)
                        && matches!(key, Key::Word(_))
                    {
                        table.put(key, held);
                    }
                }

                Some([pointer(table), 0])
            }
            _ => None,
        };

        match held {
            Some(held) => Some(held),
            None => self.refuse(value, named, path),
        }
    }

    /// Records that `value` at `path` is not of the type of the shape.
    fn refuse(&mut self, value: &Mixed, shape: &[u8], path: &str) -> Option<Slot> {
        self.failed = true;
        let mut problem = format!("expected {}, got ", name(shape).0).into_bytes();
        describe(value, &mut problem);
        let path = Text::new(path.as_bytes().to_vec());
        self.problems.put(Key::Text(path), [pointer(Text::new(problem)), 0]);

        None
    }

    /// Records that the key of the entry at `path` is no `int`.
    fn refuse_key(&mut self, key: &Mixed, path: &str) {
        self.failed = true;
        let mut problem = b"key expected int, got ".to_vec();
        describe(key, &mut problem);
        let path = Text::new(path.as_bytes().to_vec());
        self.problems.put(Key::Text(path), [pointer(Text::new(problem)), 0]);
    }
}

/// The type the shape at the start of `shape` names, as PHP# writes it, and what follows it.
fn name(shape: &[u8]) -> (String, &[u8]) {
    match shape {
        [b'i', rest @ ..] => ("int".to_owned(), rest),
        [b'f', rest @ ..] => ("float".to_owned(), rest),
        [b'b', rest @ ..] => ("bool".to_owned(), rest),
        [b's', rest @ ..] => ("string".to_owned(), rest),
        [b'?', held @ ..] => {
            let (held, rest) = name(held);
            (format!("{held}?"), rest)
        }
        [b'L', element @ ..] => {
            let (element, rest) = name(element);
            (format!("List<{element}>"), rest)
        }
        [b'S', element @ ..] => {
            let (element, rest) = name(element);
            (format!("Set<{element}>"), rest)
        }
        [b'M', key, value @ ..] => {
            let key = if *key == b'i' { "int" } else { "string" };
            let (value, rest) = name(value);
            (format!("Map<{key}, {value}>"), rest)
        }
        [_, rest @ ..] => ("Any?".to_owned(), rest),
        [] => (String::new(), shape),
    }
}

/// What a problem says the value is.
fn describe(value: &Mixed, out: &mut Vec<u8>) {
    match value {
        Mixed::Null => out.extend_from_slice(b"null"),
        Mixed::Bool(bool) => out.extend_from_slice(format!("bool {bool}").as_bytes()),
        Mixed::Int(int) => out.extend_from_slice(format!("int {int}").as_bytes()),
        Mixed::Float(float) => {
            out.extend_from_slice(b"float ");
            out.extend(float_text(*float, None));
        }
        Mixed::String(text) => {
            out.extend_from_slice(b"string '");
            out.extend_from_slice(&text[..text.len().min(QUOTED)]);
            out.extend_from_slice(if text.len() > QUOTED { "…'".as_bytes() } else { b"'" });
        }
        Mixed::Array(array) => {
            let listed = array.iter().enumerate().all(|(at, (key, _))| i64::try_from(at) == Ok(word(&key)));
            out.extend_from_slice(if listed { b"List" } else { b"Map" });
        }
        Mixed::Map(_) => out.extend_from_slice(b"object Sharp.Map"),
        Mixed::Set(_) => out.extend_from_slice(b"object Sharp.Set"),
        Mixed::Object(_) | Mixed::Resource(_) => out.extend_from_slice(b"object"),
    }
}

/// The `int` a key is, or -1 for a `string`, which no place in a list is.
fn word(key: &Key) -> i64 {
    match key {
        Key::Word(word) => *word,
        Key::Text(_) => -1,
        Key::Object(_) => no_object_key(),
    }
}

fn of_key(key: &Key) -> Mixed {
    match key {
        Key::Word(word) => Mixed::Int(*word),
        Key::Text(text) => Mixed::String(text.clone()),
        Key::Object(_) => no_object_key(),
    }
}

/// Whether a value of the shape is one pointer to a counted object.
fn is_counted(shape: &[u8]) -> bool {
    matches!(shape, [b's' | b'L' | b'S' | b'M', ..] | [b'?', b's' | b'L' | b'S' | b'M', ..])
}

/// The pointer a counted value is, whose holder whatever keeps it becomes.
fn pointer<T>(value: T) -> u64 {
    let value = ManuallyDrop::new(value);
    // SAFETY: every counted value is one pointer.
    unsafe { std::mem::transmute_copy::<ManuallyDrop<T>, usize>(&value) as u64 }
}

/// The counted value whose pointer `word` is, which takes its holder.
///
/// # Safety
///
/// `word` is a pointer [`pointer`] gave, which nothing else drops.
unsafe fn reference(word: u64) -> Reference {
    // SAFETY: the caller's contract above.
    unsafe { std::mem::transmute_copy::<usize, Reference>(&(word as usize)) }
}

/// Drops a value of the shape that nothing keeps.
fn drop_held(held: Option<Slot>, shape: &[u8]) {
    let Some(held) = held else { return };
    if matches!(shape, [b'a'] | [b'?', b'a']) {
        give_up(held);
    } else if is_counted(shape) && held[0] != 0 {
        // SAFETY: a counted value holds its pointer, which only this drops.
        drop(unsafe { reference(held[0]) });
    }
}

/// The `List` of the elements of the shape, or none where one of them didn't fit.
fn list_of(read: Vec<Option<Slot>>, element: &[u8]) -> Option<Slot> {
    if read.iter().any(Option::is_none) {
        for held in read {
            drop_held(held, element);
        }
        // The elements' own problems say what is wrong.
        return Some([pointer(List::<i64>::new(Vec::new())), 0]);
    }
    let slots = read.into_iter().flatten();
    let list = match element {
        [b'i' | b'f'] => pointer(List::new(slots.map(|[word, _]| word.cast_signed()).collect())),
        [b'b'] => pointer(List::new(slots.map(|[word, _]| word != 0).collect())),
        [b'a'] => {
            let values: Vec<Slot> = slots.collect();
            // SAFETY: each slot is a value of any type the list alone holds.
            pointer(unsafe { crate::value::sharp_list_mixed(values.as_ptr(), values.len()) })
        }
        // SAFETY: each slot holds the pointer of a counted value the list alone holds.
        _ => pointer(List::new(slots.map(|[word, _]| unsafe { reference(word) }).collect::<Vec<Reference>>())),
    };

    Some([list, 0])
}

// What a compiled reader of a class, an enum or a collection of them asks of a value of any type. The reader itself is
// compiled code, since it builds the program's objects.

/// A value of any type as compiled code takes one back.
#[repr(C)]
pub struct Given {
    word: u64,
    tag: u64,
}

impl Given {
    pub(crate) fn of(value: Mixed) -> Self {
        let [word, tag] = value.into_slot();
        Self { word, tag }
    }
}

/// The keys and values of an array or a `Map`, or none for any other value.
fn entries(value: *const Slot) -> Option<Vec<(Key, Mixed)>> {
    // SAFETY: each caller passes a value of any type.
    match Mixed::of_slot(&unsafe { value.read() }) {
        Mixed::Array(array) => Some(array.iter().collect()),
        Mixed::Map(table) => {
            Some(table.iter().map(|(key, slot)| (key.clone(), Mixed::of_slot(&[slot[0], slot[1]]))).collect())
        }
        _ => None,
    }
}

/// What a value is to a reader: 1 an array or a `Map`, 2 an object, 3 an array that is a list, and 0 neither.
///
/// # Safety
///
/// `value` points at a value of any type.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_parse_kind(value: *const Slot) -> i64 {
    // SAFETY: the caller's contract above.
    match Mixed::of_slot(&unsafe { value.read() }) {
        Mixed::Array(array) => {
            let listed = array.iter().enumerate().all(|(at, (key, _))| i64::try_from(at) == Ok(word(&key)));
            if listed { 3 } else { 1 }
        }
        Mixed::Map(_) => 1,
        Mixed::Object(_) => 2,
        _ => 0,
    }
}

/// The value of the key in the array or the `Map`. PHP keys a `string` of digits under its `int`, in an array only.
fn field(value: *const Slot, name: &[u8]) -> Option<Mixed> {
    let text = || Key::Text(Text::new(name.to_vec()));
    // SAFETY: each caller passes a value of any type.
    match Mixed::of_slot(&unsafe { value.read() }) {
        Mixed::Array(array) => {
            let number = std::str::from_utf8(name).ok().and_then(|name| name.parse::<i64>().ok());
            let number = number.filter(|number| number.to_string().as_bytes() == name);

            array.get(&number.map_or_else(text, Key::Word))
        }
        Mixed::Map(table) => {
            let wanted = text();
            let found = table.iter().find(|(key, _)| **key == wanted);

            found.map(|(_, slot)| Mixed::of_slot(&[slot[0], slot[1]]))
        }
        // An object's public properties, as a `Map`'s keys.
        Mixed::Object(object) => {
            let shape = crate::names::shape(&object)?;
            let public = shape.properties.into_iter().filter(|property| property.name == name);

            public
                .filter(|property| crate::names::reaches(property.visibility, &property.declared_by, b""))
                .map(|property| property.value)
                .next()
        }
        _ => None,
    }
}

/// Whether the array or the `Map` has the key.
///
/// # Safety
///
/// `value` points at a value of any type.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_parse_has(value: *const Slot, name: ManuallyDrop<Text>) -> bool {
    field(value, &name).is_some()
}

/// The value of the key in the array or the `Map`, or null.
///
/// # Safety
///
/// `value` points at a value of any type.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_parse_get(value: *const Slot, name: ManuallyDrop<Text>) -> Given {
    Given::of(field(value, &name).unwrap_or(Mixed::Null))
}

/// The variables of a query string, as PHP's `parse_str` reads them, each under its name.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_parse_query(text: ManuallyDrop<Text>) -> Keyed {
    let mut values = Keyed::of_mixed();
    for (key, value) in parse_str(&text, &mut crate::names::warn).iter() {
        values.put(key, value.into_slot());
    }

    values
}

/// The values of the array or the `Map`, as a list, or the value as it is, which a `Set` is read from.
///
/// # Safety
///
/// `value` points at a value of any type.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_parse_values(value: *const Slot) -> Given {
    let list = entries(value).map(|entries| Mixed::Array(Array::list(entries.into_iter().map(|(_, each)| each))));
    // SAFETY: the caller's contract above.
    Given::of(list.unwrap_or_else(|| Mixed::of_slot(&unsafe { value.read() })))
}

/// The number or the bool the value holds as text, as query text holds one.
///
/// `read_as` is 0 for an int as `Int.parse` reads it, 1 for a float as `Float.parse` does, and 2 for a bool as `true`
/// or `false`. Any other value is given as it is.
///
/// # Safety
///
/// `value` points at a value of any type.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_parse_text(value: *const Slot, read_as: i64) -> Given {
    // SAFETY: the caller's contract above.
    let held = Mixed::of_slot(&unsafe { value.read() });
    let read = match &held {
        Mixed::String(text) => scalar(text, read_as),
        _ => None,
    };

    Given::of(read.unwrap_or(held))
}

fn scalar(text: &[u8], read_as: i64) -> Option<Mixed> {
    if read_as == 2 {
        return match text {
            b"true" => Some(Mixed::Bool(true)),
            b"false" => Some(Mixed::Bool(false)),
            _ => None,
        };
    }
    if !is_numeric(text) {
        return None;
    }
    let (number, float) = numeric_prefix(text)?;
    // A whole number past an int's range is a float, as PHP reads it.
    let whole = if float { None } else { number.parse::<i64>().ok() };
    match (read_as, whole) {
        (0, whole) => whole.map(Mixed::Int),
        (_, Some(whole)) => Some(Mixed::Float(whole as f64)),
        (_, None) => number.parse::<f64>().ok().map(Mixed::Float),
    }
}

/// The value of the key in an array or a `Map` that holds that one key alone, or null.
///
/// # Safety
///
/// `value` points at a value of any type.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_parse_sealed(value: *const Slot, name: ManuallyDrop<Text>) -> Given {
    let sole = entries(value).is_some_and(|entries| entries.len() == 1);

    Given::of(field(value, &name).filter(|_| sole).unwrap_or(Mixed::Null))
}

/// The values of the array, in its order.
///
/// # Safety
///
/// `value` points at a value of any type.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_parse_entries(value: *const Slot) -> List<Reference> {
    let slots: Vec<Slot> = entries(value).unwrap_or_default().into_iter().map(|(_, each)| each.into_slot()).collect();
    // SAFETY: each slot is a value of any type the list alone holds.
    let list = unsafe { crate::value::sharp_list_mixed(slots.as_ptr(), slots.len()) };
    // SAFETY: a `List` is one pointer, whatever it holds.
    unsafe { std::mem::transmute(list) }
}

/// The keys of the array or the `Map`, each as a `string`.
///
/// # Safety
///
/// `value` points at a value of any type.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_parse_keys(value: *const Slot) -> List<Reference> {
    let keys: Vec<Text> = entries(value)
        .unwrap_or_default()
        .into_iter()
        .map(|(key, _)| match key {
            Key::Text(text) => text,
            Key::Word(word) => Text::new(word.to_string().into_bytes()),
            Key::Object(_) => no_object_key(),
        })
        .collect();
    // SAFETY: a `List` is one pointer, whatever it holds.
    unsafe { std::mem::transmute(List::new(keys)) }
}

/// The problem of a value that is not what `expected` names, as "expected int, got string 'abc'".
///
/// # Safety
///
/// `value` points at a value of any type.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_parse_problem(value: *const Slot, expected: ManuallyDrop<Text>) -> Text {
    let mut problem = b"expected ".to_vec();
    problem.extend_from_slice(&expected);
    problem.extend_from_slice(b", got ");
    // SAFETY: the caller's contract above.
    describe(&Mixed::of_slot(&unsafe { value.read() }), &mut problem);

    Text::new(problem)
}

/// Begins the problem of a struct or a class a read couldn't build. It stands only once an `int` key's entry writes
/// its path bare, apart from the path of the class's own problems, as in PHP's engine.
const UNBUILT: u8 = 0;

/// The problem of the struct or class the read couldn't build from the value.
///
/// # Safety
///
/// `value` points at a value of any type.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_parse_unbuilt(value: *const Slot, expected: ManuallyDrop<Text>) -> Text {
    // SAFETY: the caller's contract above.
    let problem = unsafe { sharp_parse_problem(value, expected) };

    Text::new([&[UNBUILT][..], &problem].concat())
}

/// Adds each problem of `found` that `at` gives a path and a text, at that path.
pub(crate) fn add(problems: &mut Keyed, found: &Keyed, at: impl Fn(&[u8], &[u8]) -> Option<(Vec<u8>, Vec<u8>)>) {
    for (key, slot) in found.iter() {
        let Key::Text(own) = &*key else { continue };
        // A `Map<string, string>` holds each `string` as its pointer alone.
        // SAFETY: the slot's first word is the pointer of a `string` the table holds.
        let held = ManuallyDrop::new(unsafe { std::mem::transmute::<usize, Text>(slot[0] as usize) });
        let Some((path, problem)) = at(own, &held) else { continue };
        problems.put(Key::Text(Text::new(path)), [pointer(Text::new(problem)), 0]);
    }
}

/// Adds each problem of `found` to `problems`, under `path` and then its own path.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_parse_merge(problems: &mut Keyed, found: ManuallyDrop<Keyed>, path: ManuallyDrop<Text>) {
    add(problems, &found, |own, problem| {
        (problem.first() != Some(&UNBUILT)).then(|| ([&path[..], own].concat(), problem.to_vec()))
    });
}

/// Adds each problem of a `Map`'s entry to `problems`, writing the entry's path, `read`, as `written`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_parse_entry(
    problems: &mut Keyed,
    found: ManuallyDrop<Keyed>,
    read: ManuallyDrop<Text>,
    written: ManuallyDrop<Text>,
) {
    add(problems, &found, |own, problem| match own.strip_prefix(&read[..]) {
        Some(below) if read[..] != written[..] => {
            let problem = problem.strip_prefix(&[UNBUILT]).unwrap_or(problem);

            Some(([&written[..], below].concat(), problem.to_vec()))
        }
        _ => Some((own.to_vec(), problem.to_vec())),
    });
}

/// Adds each problem of `found` that has a path of its own, below `path`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_parse_under(problems: &mut Keyed, found: ManuallyDrop<Keyed>, path: ManuallyDrop<Text>) {
    add(problems, &found, |own, problem| {
        let below = || if path.is_empty() { own.to_vec() } else { [&path[..], b".", own].concat() };

        (!own.is_empty()).then(|| (below(), problem.to_vec()))
    });
}

/// Adds the problem of `found` with the whole value, at `path`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_parse_here(problems: &mut Keyed, found: ManuallyDrop<Keyed>, path: ManuallyDrop<Text>) {
    add(problems, &found, |own, problem| own.is_empty().then(|| (path.to_vec(), problem.to_vec())));
}
