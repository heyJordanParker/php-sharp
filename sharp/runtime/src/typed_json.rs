//! `Json.parse` of a text that holds what its type says, straight into the program's objects.
//!
//! Compiled code reads a text the usual way as a value of any type first, and then each part of that into the type, which
//! finds every problem. Most texts have none. This reads such a text once, with nothing in between, and gives up on any
//! other, which is then read the usual way.

use std::mem::ManuallyDrop;
use std::ptr::NonNull;

use crate::json;
use crate::value;
use crate::value::Header;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::List;
use crate::value::Reference;
use crate::value::Text;

/// How deep a value may stand in others. The usual way says what is wrong with one that is deeper.
const DEEPEST: usize = 256;

/// Bytes compiled code holds for as long as the program.
#[repr(C)]
struct Words {
    at: *const u8,
    length: usize,
}

impl Words {
    fn get(&self) -> &'static [u8] {
        // SAFETY: compiled code writes each with the count of the bytes it points at, which are constants.
        unsafe { std::slice::from_raw_parts(self.at, self.length) }
    }
}

/// What a text is read into, as compiled code lays it out.
///
/// A shape is one of `i`, `f`, `b` and `s`, or `?`, `L` or `Ms` before the shape of what it holds, or `O` or `E` before
/// one byte: the place of the class, or of the enum, in the lists here.
#[repr(C)]
pub struct Plan {
    shape: Words,
    classes: *const Class,
    enums: *const Cases,
}

// SAFETY: each is a constant of the program, which every thread only reads.
unsafe impl Sync for Plan {}

/// How an object of a class is built.
#[repr(C)]
struct Class {
    /// An object as its constructor leaves it, but for what the fields below hold.
    image: *const u8,
    size: usize,
    count: usize,
    fields: *const Field,
}

#[repr(C)]
struct Field {
    key: Words,
    shape: Words,
    offset: usize,
    /// 1 where the object is as it should be when the text leaves the field out.
    optional: u64,
}

/// The cases of a backed enum.
#[repr(C)]
struct Cases {
    count: usize,
    cases: *const Case,
}

#[repr(C)]
struct Case {
    /// The value of a case backed by a `string`, and no bytes at null for one backed by an `int`.
    text: Words,
    int: i64,
    object: *mut Header,
}

/// Reads the text by the plan, and writes the value to the slot at `out`, which holds nothing. It writes nothing, and
/// gives false, where the text holds anything the plan has no place for.
///
/// # Safety
///
/// The plan is one compiled code wrote for the slot's type.
#[expect(clippy::cast_ptr_alignment, reason = "the slot is a pointer's")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_json_typed(text: ManuallyDrop<Text>, plan: &'static Plan, out: *mut u8) -> bool {
    let mut reader = Reader { json: &text, at: 0, plan, depth: 0, words: Vec::new(), held: Vec::new() };
    let mut slot = 0usize;
    // SAFETY: a plan is of a counted value, which is one pointer.
    let read = unsafe { reader.read(plan.shape.get(), (&raw mut slot).cast()) };
    let whole = read.is_some() && {
        reader.space();

        reader.at == text.len()
    };
    if whole {
        // SAFETY: the caller's contract above.
        unsafe { out.cast::<usize>().write(slot) };
    } else if let Some(object) = NonNull::new(std::ptr::with_exposed_provenance_mut::<Header>(slot)) {
        // SAFETY: the slot is the one holder of what was read so far.
        drop(unsafe { Reference::given(object) });
    }

    whole
}

struct Reader<'json> {
    json: &'json [u8],
    at: usize,
    plan: &'static Plan,
    depth: usize,
    /// The numbers of the lists being read, one list's after those of the lists around it.
    words: Vec<i64>,
    /// As `words`, for lists of counted values.
    held: Vec<Reference>,
}

impl Reader<'_> {
    #[inline]
    fn space(&mut self) {
        while let Some(b' ' | b'\n' | b'\r' | b'\t') = self.json.get(self.at) {
            self.at += 1;
        }
    }

    /// Reads the byte where it is the next token, and says whether it was.
    #[inline]
    fn takes(&mut self, byte: u8) -> bool {
        if self.json.get(self.at) != Some(&byte) {
            self.space();
            if self.json.get(self.at) != Some(&byte) {
                return false;
            }
        }
        self.at += 1;

        true
    }

    #[inline]
    fn expect(&mut self, byte: u8) -> Option<()> {
        self.takes(byte).then_some(())
    }

    fn word(&mut self, word: &[u8]) -> bool {
        let found = self.json[self.at..].starts_with(word);
        self.at += if found { word.len() } else { 0 };

        found
    }

    /// Reads a value of the shape into the slot at `to`, which is all zero. What a failed read left there is a value the
    /// slot's holder can let go of.
    ///
    /// # Safety
    ///
    /// `to` is a slot of the shape's type.
    #[expect(clippy::cast_ptr_alignment, reason = "a value lies where its own type may")]
    unsafe fn read(&mut self, shape: &[u8], to: *mut u8) -> Option<()> {
        self.space();
        match shape {
            [b'?', held @ ..] => {
                if self.word(b"null") {
                    return Some(());
                }
                // SAFETY: the value starts the `T?`.
                unsafe { self.read(held, to) }?;
                let there = match held {
                    [b'i' | b'f'] => 8,
                    [b'b'] => 1,
                    _ => return Some(()),
                };
                // SAFETY: the flag of a `T?` that is not counted follows its value.
                let flag = unsafe { to.add(there) };
                // SAFETY: as above.
                unsafe { flag.write(1) };
            }
            [b'i'] => {
                let int = self.int()?;
                // SAFETY: an `int` is an `i64`.
                unsafe { to.cast::<i64>().write(int) };
            }
            [b'f'] => {
                let float = self.float()?;
                // SAFETY: a `float` is an `f64`.
                unsafe { to.cast::<f64>().write(float) };
            }
            [b'b'] => {
                let bool = self.bool()?;
                // SAFETY: a `bool` is one byte.
                unsafe { to.write(u8::from(bool)) };
            }
            _ => {
                let held = self.counted(shape)?;
                // SAFETY: a counted value is one pointer.
                unsafe { to.cast::<ManuallyDrop<Reference>>().write(ManuallyDrop::new(held)) };
            }
        }

        Some(())
    }

    /// Reads a counted value of the shape.
    fn counted(&mut self, shape: &[u8]) -> Option<Reference> {
        match shape {
            [b's'] => Some(reference(self.text()?)),
            [b'O', place] => self.object(usize::from(*place)),
            [b'E', place] => self.case(usize::from(*place)),
            [b'L', element @ ..] => self.list(element),
            [b'M', b's', element @ ..] => self.map(element),
            _ => None,
        }
    }

    fn object(&mut self, place: usize) -> Option<Reference> {
        // SAFETY: a shape names a class of the plan's.
        let class = unsafe { self.plan.classes.add(place) };
        // SAFETY: as above.
        let class = unsafe { &*class };
        // SAFETY: compiled code writes `count` fields at `fields`, which are constants.
        let fields = unsafe { std::slice::from_raw_parts(class.fields, class.count) };
        self.enter(b'{')?;
        let object = new_object(class);
        let start = object.object_pointer().as_ptr().cast::<u8>();
        let mut seen = 0u64;
        let mut next = 0;
        if !self.takes(b'}') {
            loop {
                self.expect(b'"')?;
                match self.field(fields, next)? {
                    Some(found) => {
                        self.expect(b':')?;
                        // The usual way keeps the last of two members of one name.
                        if (seen >> found) & 1 == 1 {
                            return None;
                        }
                        seen |= 1 << found;
                        let field = &fields[found];
                        // SAFETY: the offset is of a slot of the field's shape, which nothing has written.
                        let slot = unsafe { start.add(field.offset) };
                        // SAFETY: as above.
                        unsafe { self.read(field.shape.get(), slot) }?;
                        next = found + 1;
                    }
                    None => {
                        self.expect(b':')?;
                        self.at = json::skipped(self.json, self.at, DEEPEST)?;
                    }
                }
                if !self.takes(b',') {
                    self.expect(b'}')?;
                    break;
                }
            }
        }
        self.depth -= 1;
        for (at, field) in fields.iter().enumerate() {
            if (seen >> at) & 1 == 0 && field.optional == 0 {
                return None;
            }
        }

        Some(object)
    }

    /// The field whose key stands after a quote, the one at `next` most often, or none for a key no field has.
    #[inline]
    fn field(&mut self, fields: &[Field], next: usize) -> Option<Option<usize>> {
        let rest = &self.json[self.at..];
        let is = |field: &Field| {
            let key = field.key.get();

            rest.get(key.len()) == Some(&b'"') && rest.starts_with(key)
        };
        let found = match fields.get(next) {
            Some(field) if is(field) => Some(next),
            _ => fields.iter().position(is),
        };
        if let Some(found) = found {
            self.at += fields[found].key.length + 1;
            return Some(Some(found));
        }
        // A key with an escape can be a field's all the same.
        let end = rest.iter().position(|byte| matches!(byte, b'"' | b'\\' | 0..0x20))?;
        if rest[end] != b'"' || std::str::from_utf8(&rest[..end]).is_err() {
            return None;
        }
        self.at += end + 1;

        Some(None)
    }

    fn enter(&mut self, open: u8) -> Option<()> {
        self.expect(open)?;
        self.depth += 1;

        (self.depth < DEEPEST).then_some(())
    }

    fn list(&mut self, element: &[u8]) -> Option<Reference> {
        self.enter(b'[')?;
        let (words, held) = (self.words.len(), self.held.len());
        if !self.takes(b']') {
            loop {
                self.space();
                match element {
                    [b'i'] => {
                        let int = self.int()?;
                        self.words.push(int);
                    }
                    [b'f'] => {
                        let float = self.float()?;
                        self.words.push(float.to_bits().cast_signed());
                    }
                    [b'b'] => {
                        let bool = self.bool()?;
                        self.words.push(i64::from(bool));
                    }
                    _ => {
                        let value = self.counted(element)?;
                        self.held.push(value);
                    }
                }
                if !self.takes(b',') {
                    self.expect(b']')?;
                    break;
                }
            }
        }
        self.depth -= 1;

        Some(match element {
            [b'i' | b'f'] => {
                let list = List::new(self.words[words..].to_vec());
                self.words.truncate(words);
                reference(list)
            }
            [b'b'] => {
                let list: List<bool> = List::new(self.words[words..].iter().map(|word| *word != 0).collect());
                self.words.truncate(words);
                reference(list)
            }
            _ => reference(List::new(self.held.drain(held..).collect::<Vec<Reference>>())),
        })
    }

    fn map(&mut self, element: &[u8]) -> Option<Reference> {
        self.enter(b'{')?;
        let counted = !matches!(element, [b'i' | b'f' | b'b']);
        let mut table = Keyed::new(counted);
        if !self.takes(b'}') {
            loop {
                self.space();
                let key = self.text()?;
                self.expect(b':')?;
                self.space();
                let value = match element {
                    [b'i'] => self.int()?.cast_unsigned(),
                    [b'f'] => self.float()?.to_bits(),
                    [b'b'] => u64::from(self.bool()?),
                    _ => ManuallyDrop::new(self.counted(element)?).object_pointer().as_ptr().addr() as u64,
                };
                table.put(Key::Text(key), [value, 0]);
                if !self.takes(b',') {
                    self.expect(b'}')?;
                    break;
                }
            }
        }
        self.depth -= 1;

        Some(reference(table))
    }

    fn case(&mut self, place: usize) -> Option<Reference> {
        // SAFETY: a shape names an enum of the plan's.
        let cases = unsafe { self.plan.enums.add(place) };
        // SAFETY: as above.
        let cases = unsafe { &*cases };
        // SAFETY: compiled code writes `count` cases at `cases`, which are constants.
        let cases = unsafe { std::slice::from_raw_parts(cases.cases, cases.count) };
        let found = if self.json.get(self.at) == Some(&b'"') {
            let text = self.text()?;

            cases.iter().find(|case| !case.text.at.is_null() && case.text.get() == &*text)?
        } else {
            let int = self.int()?;

            cases.iter().find(|case| case.text.at.is_null() && case.int == int)?
        };
        let object = NonNull::new(found.object)?;

        // SAFETY: a case lives as long as the program.
        Some(unsafe { Reference::hold(object) })
    }

    fn bool(&mut self) -> Option<bool> {
        if self.word(b"true") { Some(true) } else { self.word(b"false").then_some(false) }
    }

    /// Reads the digits at `at`, and gives the number they are and how many they were, or none past what 18 hold.
    #[inline]
    fn digits(&mut self) -> Option<(u64, usize)> {
        let (mut number, from) = (0u64, self.at);
        while let Some(digit @ b'0'..=b'9') = self.json.get(self.at) {
            number = number.wrapping_mul(10).wrapping_add(u64::from(digit - b'0'));
            self.at += 1;
        }
        let count = self.at - from;

        (1..=18).contains(&count).then_some((number, count))
    }

    fn int(&mut self) -> Option<i64> {
        let negative = self.word(b"-");
        let zero = self.json.get(self.at) == Some(&b'0');
        let (number, count) = self.digits()?;
        if zero && count > 1 || matches!(self.json.get(self.at), Some(b'.' | b'e' | b'E')) {
            return None;
        }
        let number = number.cast_signed();

        Some(if negative { -number } else { number })
    }

    fn float(&mut self) -> Option<f64> {
        let from = self.at;
        let negative = self.word(b"-");
        let zero = self.json.get(self.at) == Some(&b'0');
        let (whole, count) = self.digits()?;
        if zero && count > 1 {
            return None;
        }
        let (mut fraction, mut places) = (0, 0);
        if self.word(b".") {
            (fraction, places) = self.digits()?;
        }
        let exponent = self.word(b"e") || self.word(b"E");
        if exponent {
            let _ = self.word(b"+") || self.word(b"-");
            self.digits()?;
        }
        // A whole number a `float` holds exactly, by a power of ten it holds exactly, is rounded once.
        if !exponent
            && count + places <= 18
            && let mantissa = whole * 10u64.pow(u32::try_from(places).ok()?) + fraction
            && mantissa <= 1 << 53
        {
            return Some(quotient(mantissa, places, negative));
        }

        std::str::from_utf8(&self.json[from..self.at]).ok()?.parse().ok()
    }

    fn text(&mut self) -> Option<Text> {
        self.expect(b'"')?;
        let rest = &self.json[self.at..];
        let (end, plain) = plain_run(rest);
        match rest.get(end)? {
            b'"' => {
                let held = &rest[..end];
                if !plain && std::str::from_utf8(held).is_err() {
                    return None;
                }
                self.at += end + 1;

                Some(Text::copied(held))
            }
            b'\\' => {
                let (held, at) = json::unescaped(self.json, self.at - 1)?;
                self.at = at;

                Some(Text::new(held))
            }
            _ => None,
        }
    }
}

/// The `float` of a whole number it holds exactly, `places` of whose digits stand after the point.
#[expect(clippy::cast_precision_loss, reason = "a `float` holds each whole number up to 2 to the power of 53")]
#[expect(clippy::float_arithmetic, reason = "the JSON's own number")]
fn quotient(mantissa: u64, places: usize, negative: bool) -> f64 {
    const POWERS: [f64; 19] =
        [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18];

    let value = mantissa as f64 / POWERS[places];

    if negative { -value } else { value }
}

/// How many bytes go before the first quote, backslash or control character, and whether each of them is ASCII.
#[inline]
fn plain_run(bytes: &[u8]) -> (usize, bool) {
    const ONES: u64 = u64::MAX / 255;
    const HIGH: u64 = ONES << 7;

    let mut at = 0;
    let mut high = 0;
    // A byte's high bit is set where it is zero, or less than what is taken from it.
    let zero = |word: u64| word.wrapping_sub(ONES) & !word & HIGH;
    while let Some(eight) = bytes.get(at..at + 8).and_then(|eight| <[u8; 8]>::try_from(eight).ok()) {
        let word = value::word(eight);
        let ends = zero(word ^ (ONES * u64::from(b'"')))
            | zero(word ^ (ONES * u64::from(b'\\')))
            | (word.wrapping_sub(ONES * 0x20) & !word & HIGH);
        if ends != 0 {
            break;
        }
        high |= word & HIGH;
        at += 8;
    }
    let mut ascii = high == 0;
    while let Some(byte) = bytes.get(at).filter(|byte| !matches!(byte, b'"' | b'\\' | 0..0x20)) {
        ascii &= byte.is_ascii();
        at += 1;
    }

    (at, ascii)
}

/// The holder a counted value is, which is one pointer.
fn reference<T>(value: T) -> Reference {
    const { assert!(size_of::<T>() == size_of::<Reference>(), "a counted value is one pointer") };
    // SAFETY: a text, a list and a table are each one `Reference`, which the value gives up.
    unsafe { std::mem::transmute_copy(&ManuallyDrop::new(value)) }
}

fn new_object(class: &Class) -> Reference {
    #[cfg(feature = "budget")]
    let object = crate::budget::sharp_budget_malloc(class.size);
    // SAFETY: mimalloc takes any size.
    #[cfg(not(feature = "budget"))]
    let object = unsafe { mi_malloc(class.size) };
    let Some(object) = NonNull::new(object.cast::<u8>()) else {
        crate::throw::sharp_out_of_memory();
    };
    // SAFETY: the image and the object are both of the class's size.
    unsafe { object.as_ptr().copy_from_nonoverlapping(class.image, class.size) };

    // SAFETY: the image is of an object with one holder.
    unsafe { Reference::given(object.cast()) }
}

#[cfg(not(feature = "budget"))]
unsafe extern "C" {
    fn mi_malloc(size: usize) -> *mut std::ffi::c_void;
}
