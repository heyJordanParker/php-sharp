//! What a program's files say of each class and function, as the compiler writes it for reflection: a text of lines for
//! each, read the first time something asks for it.

use std::iter::Peekable;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::PoisonError;
use std::sync::RwLock;

use crate::compiled;
use crate::defined;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::text_of;
use crate::names;
use crate::value::Key;
use crate::value::Text;

const LINE: u8 = 1;
const FIELD: u8 = 2;
const WORD: u8 = 3;
const ESCAPE: u8 = 4;

pub(super) const PUBLIC: i64 = 1;
pub(super) const PROTECTED: i64 = 2;
pub(super) const PRIVATE: i64 = 4;
pub(super) const STATIC: i64 = 16;
pub(super) const FINAL: i64 = 32;
pub(super) const ABSTRACT: i64 = 64;
pub(super) const READONLY: i64 = 128;
pub(super) const READONLY_CLASS: i64 = 1 << 16;

/// The modifiers that say who reaches a member, and those PHP's `getModifiers` of one gives.
pub(super) const ACCESS: i64 = PUBLIC | PROTECTED | PRIVATE;

pub(super) struct Attribute {
    pub(super) name: Vec<u8>,
    /// The words of the array of its arguments.
    pub(super) arguments: Vec<u8>,
}

pub(super) struct Constant {
    pub(super) name: Vec<u8>,
    pub(super) modifiers: i64,
    pub(super) kind: Vec<u8>,
    pub(super) doc: Vec<u8>,
    pub(super) case: bool,
    /// The words of its value, and nothing for a case with none.
    pub(super) value: Vec<u8>,
    pub(super) attributes: Vec<Attribute>,
}

#[derive(Clone)]
pub(super) struct Property {
    pub(super) name: Vec<u8>,
    pub(super) modifiers: i64,
    pub(super) kind: Vec<u8>,
    pub(super) doc: Vec<u8>,
    /// A letter for each thing it is: `P` promoted, `g` and `s` a hook it has, `d` a default.
    pub(super) marks: Vec<u8>,
    pub(super) value: Vec<u8>,
    pub(super) attributes: Arc<[Attribute]>,
}

#[derive(Clone)]
pub(super) struct Parameter {
    pub(super) name: Vec<u8>,
    pub(super) kind: Vec<u8>,
    /// A letter for each thing it is: `o` optional, `r` by reference, `v` variadic, `d` a default, `P` promoted.
    pub(super) marks: Vec<u8>,
    pub(super) value: Vec<u8>,
    pub(super) attributes: Arc<[Attribute]>,
}

/// A method, a function or a closure.
pub(super) struct Called {
    pub(super) name: Vec<u8>,
    pub(super) modifiers: i64,
    pub(super) returns: Vec<u8>,
    pub(super) doc: Vec<u8>,
    /// `r` where it gives a reference, and `g` where it is a generator.
    pub(super) marks: Vec<u8>,
    pub(super) lines: (i64, i64),
    pub(super) parameters: Vec<Parameter>,
    pub(super) attributes: Vec<Attribute>,
}

/// What a file says of one class, or of one function, whose `called` is the one it holds.
#[derive(Default)]
pub(super) struct Declaration {
    pub(super) name: Vec<u8>,
    /// `c` a class, `n` one with no name, `i` an interface, `t` a trait, `e` an enum, and `f` a function.
    pub(super) kind: u8,
    pub(super) flags: i64,
    pub(super) file: Vec<u8>,
    pub(super) lines: (i64, i64),
    pub(super) doc: Vec<u8>,
    /// The type of an enum's cases.
    pub(super) backing: Vec<u8>,
    /// The class it extends, or the one a closure is written in.
    pub(super) parent: Vec<u8>,
    pub(super) interfaces: Vec<Vec<u8>>,
    pub(super) traits: Vec<Vec<u8>>,
    pub(super) attributes: Vec<Attribute>,
    pub(super) constants: Vec<Constant>,
    pub(super) properties: Vec<Property>,
    pub(super) called: Vec<Called>,
}

enum Held {
    Written(Vec<u8>, Vec<u8>),
    Read(Arc<Declaration>),
}

type Declarations = hashbrown::HashMap<Vec<u8>, Held, foldhash::fast::RandomState>;

static DECLARED: LazyLock<RwLock<Declarations>> = LazyLock::new(RwLock::default);

/// Keeps what the program's files say of the class of the name, or of the function, whose name ends in `()`.
pub fn describe(name: &[u8], text: &[u8]) {
    let held = Held::Written(name.to_vec(), text.to_vec());
    DECLARED.write().unwrap_or_else(PoisonError::into_inner).insert(name.to_ascii_lowercase(), held);
}

/// As [`describe`], for a compiled program.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_describe(name: Text, text: Text) {
    let [name, text] = [name, text].map(std::mem::ManuallyDrop::new);
    describe(&name, &text);
}

/// What the program's files say of the class, or none for one of PHP's own.
pub(super) fn of(name: &[u8]) -> Option<Arc<Declaration>> {
    let name = name.strip_prefix(b"\\").unwrap_or(name).to_ascii_lowercase();
    let (declared, text) = match DECLARED.read().unwrap_or_else(PoisonError::into_inner).get(&name)? {
        Held::Read(held) => return Some(Arc::clone(held)),
        Held::Written(declared, text) => (declared.clone(), text.clone()),
    };
    let held = Arc::new(read(declared, &text));
    DECLARED.write().unwrap_or_else(PoisonError::into_inner).insert(name, Held::Read(Arc::clone(&held)));

    Some(held)
}

/// What they say of the function of the name.
pub(super) fn function(name: &[u8]) -> Option<Arc<Declaration>> {
    of(&[name, b"()"].concat())
}

fn plain(text: &[u8]) -> Vec<u8> {
    let mut plain = Vec::with_capacity(text.len());
    let mut bytes = text.iter();
    while let Some(&byte) = bytes.next() {
        plain.push(match byte {
            ESCAPE => bytes.next().map_or(ESCAPE, |byte| byte.wrapping_sub(64)),
            byte => byte,
        });
    }

    plain
}

fn number(text: &[u8]) -> i64 {
    std::str::from_utf8(text).ok().and_then(|text| text.parse().ok()).unwrap_or(0)
}

fn listed(text: &[u8]) -> Vec<Vec<u8>> {
    text.split(|byte| *byte == b'|').filter(|name| !name.is_empty()).map(<[u8]>::to_vec).collect()
}

fn read(name: Vec<u8>, text: &[u8]) -> Declaration {
    let mut held = Declaration { name, ..Declaration::default() };
    // The attributes of a line follow it, so each goes to what the line before them gave.
    let mut lines = text.split(|byte| *byte == LINE).peekable();
    while let Some(line) = lines.next() {
        let fields: Vec<&[u8]> = line.split(|byte| *byte == FIELD).collect();
        let field = |at: usize| fields.get(at).copied().unwrap_or_default();
        let attributes = attributes(&mut lines);
        match field(0) {
            b"c" => {
                held.kind = field(1).first().copied().unwrap_or(b'c');
                held.flags = number(field(2));
                held.file = plain(field(3));
                held.lines = (number(field(4)), number(field(5)));
                held.doc = plain(field(6));
                held.backing = field(7).to_vec();
                held.parent = plain(field(8));
                held.interfaces = listed(field(9));
                held.traits = listed(field(10));
                held.attributes = attributes;
            }
            b"k" => held.constants.push(Constant {
                name: field(1).to_vec(),
                modifiers: number(field(2)),
                kind: field(3).to_vec(),
                doc: plain(field(4)),
                case: field(5) == b"c",
                value: field(6).to_vec(),
                attributes,
            }),
            b"v" => held.properties.push(Property {
                name: field(1).to_vec(),
                modifiers: number(field(2)),
                kind: field(3).to_vec(),
                doc: plain(field(4)),
                marks: field(5).to_vec(),
                value: field(6).to_vec(),
                attributes: attributes.into(),
            }),
            b"m" => held.called.push(Called {
                name: field(1).to_vec(),
                modifiers: number(field(2)),
                returns: field(3).to_vec(),
                doc: plain(field(4)),
                marks: field(5).to_vec(),
                lines: (number(field(6)), number(field(7))),
                parameters: Vec::new(),
                attributes,
            }),
            b"p" => {
                let parameter = Parameter {
                    name: field(1).to_vec(),
                    kind: field(2).to_vec(),
                    marks: field(3).to_vec(),
                    value: field(4).to_vec(),
                    attributes: attributes.into(),
                };
                if let Some(called) = held.called.last_mut() {
                    called.parameters.push(parameter);
                }
            }
            _ => {}
        }
    }
    if held.kind == b'e' {
        // PHP gives each case its name, and one of an enum with a type its value.
        let mut given = vec![(&b"name"[..], b"string".to_vec())];
        if !held.backing.is_empty() {
            given.push((b"value", held.backing.clone()));
        }
        for (name, kind) in given {
            held.properties.push(Property {
                name: name.to_vec(),
                modifiers: PUBLIC | READONLY,
                kind,
                doc: Vec::new(),
                marks: Vec::new(),
                value: Vec::new(),
                attributes: Arc::from([]),
            });
        }
    }

    held
}

fn attributes<'text>(lines: &mut Peekable<impl Iterator<Item = &'text [u8]>>) -> Vec<Attribute> {
    let mut attributes = Vec::new();
    while let Some(line) = lines.next_if(|line| line.starts_with(&[b'a', FIELD])) {
        let mut fields = line.split(|byte| *byte == FIELD).skip(1);
        let name = fields.next().unwrap_or_default().to_vec();
        attributes.push(Attribute { name, arguments: fields.next().unwrap_or_default().to_vec() });
    }

    attributes
}

impl Declaration {
    /// The place of the class's own method of the name.
    pub(super) fn method(&self, name: &[u8]) -> Option<usize> {
        self.called.iter().position(|called| called.name.eq_ignore_ascii_case(name))
    }
}

/// The declarations of the class and of each one above it, the nearest first, as far as the program's files hold them,
/// and then the name of the one of PHP's own that the last of them extends, or the class itself where it is one.
pub(super) fn lineage(class: &[u8]) -> (Vec<Arc<Declaration>>, Option<Vec<u8>>) {
    let mut held = Vec::new();
    let mut at = class.to_vec();
    while let Some(declaration) = of(&at) {
        at.clone_from(&declaration.parent);
        held.push(declaration);
        if at.is_empty() {
            return (held, None);
        }
    }

    (held, Some(at))
}

/// The names of the interfaces the class has, as PHP lists them: what it takes from its parent, then its own, each
/// after what it extends.
pub(super) fn interfaces(class: &[u8]) -> Vec<Vec<u8>> {
    let Some(held) = of(class) else {
        return names::interfaces_of(class);
    };
    let mut found: Vec<Vec<u8>> = Vec::new();
    let mut add = |names: Vec<Vec<u8>>| {
        for name in names {
            if !found.iter().any(|held| held.eq_ignore_ascii_case(&name)) {
                found.push(name);
            }
        }
    };
    if !held.parent.is_empty() {
        add(interfaces(&held.parent));
    }
    for name in &held.interfaces {
        let declared = of(name).map(|held| held.name.clone()).or_else(|| names::class_named(name));
        add(vec![declared.unwrap_or_else(|| name.clone())]);
        add(interfaces(name));
    }
    if held.kind == b'e' {
        add(vec![b"UnitEnum".to_vec()]);
        if !held.backing.is_empty() {
            add(vec![b"BackedEnum".to_vec()]);
        }
    }
    if held.kind != b'i' && held.method(b"__toString").is_some() {
        add(vec![b"Stringable".to_vec()]);
    }

    found
}

/// The declaration that has the constant of the name for the class, and its place there.
pub(super) fn constant(class: &[u8], name: &[u8]) -> Option<(Arc<Declaration>, usize)> {
    let (held, _) = lineage(class);
    let above = interfaces(class);
    let above = above.iter().filter_map(|name| of(name));
    for (place, declaration) in held.into_iter().chain(above).enumerate() {
        let at = declaration.constants.iter().position(|held| held.name == name);
        if let Some(at) = at.filter(|at| place == 0 || declaration.constants[*at].modifiers & PRIVATE == 0) {
            return Some((declaration, at));
        }
    }

    None
}

/// The value of the class's constant, as code of the class reads it, or none where it has none or PHP throws.
pub(super) fn constant_value(class: &[u8], name: &[u8]) -> Option<Mixed> {
    if let Some((declaration, at)) = constant(class, name) {
        let held = &declaration.constants[at];
        if !held.case {
            return value(&held.value);
        }
    }

    let found = names::class_constant(class, name).map(|held| held.value);

    found.or_else(|| names::built_in_constant(class, name).map(Mixed::Int))
}

/// The value the words give, or none where PHP throws for it, which this then has.
pub(super) fn value(words: &[u8]) -> Option<Mixed> {
    Words { left: words }.value()
}

/// The name of the constant the words read, as the file writes it, where they read one alone.
pub(super) fn constant_read(words: &[u8]) -> Option<Vec<u8>> {
    let mut words = Words { left: words };
    let (kind, text) = words.next()?;

    let mut names = text.split(|byte| *byte == b'|');
    let name = match kind {
        b'C' => names.next()?,
        b'D' => names.next_back()?,
        _ => return None,
    };

    words.left.is_empty().then(|| name.to_vec())
}

struct Words<'text> {
    left: &'text [u8],
}

fn refused(class: &[u8], message: &str) -> Option<Mixed> {
    assert!(names::raise(class, message), "{message}");

    None
}

impl Words<'_> {
    fn next(&mut self) -> Option<(u8, Vec<u8>)> {
        let end = self.left.iter().position(|byte| *byte == WORD)?;
        let (word, left) = (&self.left[..end], &self.left[end + 1..]);
        self.left = left;

        Some((*word.first()?, plain(&word[1..])))
    }

    /// Passes over one value, which is not read.
    fn skip(&mut self) {
        let Some((kind, text)) = self.next() else {
            return;
        };
        let values = match kind {
            b'G' | b'U' | b'W' => 1,
            b'B' | b'E' => 2,
            b'Q' => number(&text),
            b'A' => {
                for _ in 0..number(&text) {
                    let keyed = self.next().is_some_and(|(kind, _)| kind == b'K');
                    for _ in 0..=usize::from(keyed) {
                        self.skip();
                    }
                }

                0
            }
            _ => 0,
        };
        for _ in 0..values {
            self.skip();
        }
    }

    fn array(&mut self, count: i64) -> Option<Array> {
        let mut array = Array::new();
        for _ in 0..count {
            let (kind, _) = self.next()?;
            match kind {
                b'K' => {
                    let key = self.value()?;
                    array.insert(compiled::key(&key), self.value()?);
                }
                b'X' => compiled::spread(&mut array, &self.value()?),
                _ => array.push(self.value()?),
            }
        }

        Some(array)
    }

    fn value(&mut self) -> Option<Mixed> {
        let (kind, text) = self.next()?;

        Some(match kind {
            b'I' => Mixed::Int(number(&text)),
            b'F' => Mixed::Float(std::str::from_utf8(&text).ok()?.parse().ok()?),
            b'S' => Mixed::String(Text::new(text)),
            b'T' => Mixed::Bool(true),
            b'L' => Mixed::Bool(false),
            b'N' => Mixed::Null,
            b'A' => Mixed::Array(self.array(number(&text))?),
            b'C' => {
                let mut names = text.split(|byte| *byte == b'|');
                let first = names.next().unwrap_or_default();
                let found = defined::find(first).or_else(|| defined::find(names.next()?));
                let Some(found) = found else {
                    return refused(b"error", &format!("Undefined constant \"{}\"", String::from_utf8_lossy(first)));
                };

                found
            }
            b'D' => {
                let text = text.split(|byte| *byte == b'|').next().unwrap_or_default();
                let at = text.windows(2).position(|pair| pair == b"::")?;
                let (class, name) = (&text[..at], &text[at + 2..]);
                let Some(found) = constant_value(class, name) else {
                    if crate::throw::throwing() {
                        return None;
                    }
                    return refused(b"error", &format!("Undefined constant {}", String::from_utf8_lossy(text)));
                };

                found
            }
            b'G' => match self.value()? {
                Mixed::Object(object) => names::property_value(&object, &text).unwrap_or(Mixed::Null),
                _ => Mixed::Null,
            },
            b'E' => {
                let (array, key) = (self.value()?, self.value()?);
                match array {
                    Mixed::Array(array) => array.get(&compiled::key(&key)).unwrap_or(Mixed::Null),
                    _ => Mixed::Null,
                }
            }
            b'U' => {
                let value = self.value()?;
                match text.as_slice() {
                    b"-" => compiled::operator(2, &value, &Mixed::Int(-1)),
                    b"+" => compiled::operator(2, &value, &Mixed::Int(1)),
                    b"~" => compiled::operator(18, &value, &Mixed::Null),
                    _ => Mixed::Bool(!value.to_bool()),
                }
            }
            b'B' => self.both(&text)?,
            b'Q' => {
                let condition = self.value()?;
                let holds = condition.to_bool();
                if text == b"2" {
                    return if holds {
                        self.skip();
                        Some(condition)
                    } else {
                        self.value()
                    };
                }
                if !holds {
                    self.skip();
                }
                let picked = self.value()?;
                if holds {
                    self.skip();
                }

                picked
            }
            b'W' => {
                let (_, count) = self.next()?;
                let arguments = self.array(number(&count))?;
                let made = names::invoke_new_spread(&text, &arguments);
                if crate::throw::throwing() {
                    return None;
                }

                made
            }
            _ => return refused(b"error", "A value of this kind is not read by reflection yet"),
        })
    }

    fn both(&mut self, operator: &[u8]) -> Option<Mixed> {
        let one = self.value()?;
        let keeps = match operator {
            b"?" => !matches!(one, Mixed::Null),
            b"&" => !one.to_bool(),
            b"|" => one.to_bool(),
            _ => false,
        };
        if keeps {
            self.skip();

            return Some(if operator == b"?" { one } else { Mixed::Bool(operator == b"|") });
        }
        let two = self.value()?;

        Some(match operator {
            b"?" => two,
            b"&" | b"|" => Mixed::Bool(two.to_bool()),
            b"." => {
                let [one, two] = [&one, &two].map(|value| text_of(value, &mut |_| {}).to_vec());

                Mixed::String(Text::new([one, two].concat()))
            }
            numbered => compiled::operator(number(numbered).cast_unsigned(), &one, &two),
        })
    }
}

/// The entries as an array with the names as its keys.
pub(super) fn keyed(entries: impl IntoIterator<Item = (Vec<u8>, Mixed)>) -> Mixed {
    let mut array = Array::new();
    for (name, value) in entries {
        array.insert(Key::Text(Text::new(name)), value);
    }

    Mixed::Array(array)
}
