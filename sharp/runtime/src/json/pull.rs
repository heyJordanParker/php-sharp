//! What compiled code asks of a JSON text while it builds the objects of a `Json.parse<T>` from it, spec section 22.
//!
//! Compiled code reads the values in the order the text has them, and builds each object as soon as it has its fields,
//! so no array of the whole text is built first. It reads a text in which every part fits its type and no more. At the
//! first part that doesn't, each later question is answered at once with nothing, and `Json.parse` then reads the text
//! again as an array, which finds what is wrong and where.

use std::mem::ManuallyDrop;

use super::DEPTH;
use super::Decoder;
use super::JsonError;
use super::Spelled;
use crate::mixed::Mixed;
use crate::parse::Given;
use crate::parse::parse;
use crate::value::Keyed;
use crate::value::List;
use crate::value::Reference;
use crate::value::Text;

/// A JSON text that is being read.
pub struct Pull<'json> {
    decoder: Decoder<'json, true>,
    /// Whether the value read next is the first one of its list or object.
    first: bool,
    failed: bool,
}

impl Pull<'_> {
    /// What `read` gives, or none where the text has something else there.
    fn take<R>(&mut self, read: impl FnOnce(&mut Self) -> Result<R, JsonError>) -> Option<R> {
        if self.failed {
            return None;
        }
        let found = read(self).ok();
        self.failed = found.is_none();

        found
    }

    fn text(&mut self) -> Result<Text, JsonError> {
        self.starts(b'"')?;

        Ok(match self.decoder.string()? {
            Spelled::Same { bytes, ascii } => Text::of_json(bytes, ascii),
            Spelled::Changed(bytes) => Text::new(bytes),
        })
    }

    /// Goes to the next token, which starts with `byte`.
    fn starts(&mut self, byte: u8) -> Result<(), JsonError> {
        self.decoder.space()?;

        if self.decoder.json.get(self.decoder.at) == Some(&byte) { Ok(()) } else { Err(JsonError::Syntax) }
    }

    fn number(&mut self) -> Result<Mixed, JsonError> {
        self.decoder.space()?;
        match self.decoder.json.get(self.decoder.at) {
            Some(b'-' | b'0'..=b'9') => self.decoder.number(),
            _ => Err(JsonError::Syntax),
        }
    }

    fn int(&mut self) -> Result<i64, JsonError> {
        if let Mixed::Int(int) = self.number()? { Ok(int) } else { Err(JsonError::Syntax) }
    }

    #[allow(clippy::cast_precision_loss, reason = "an `int` is read as the `float` nearest to it")]
    fn float(&mut self) -> Result<f64, JsonError> {
        match self.number()? {
            Mixed::Int(int) => Ok(int as f64),
            Mixed::Float(float) => Ok(float),
            _ => Err(JsonError::Syntax),
        }
    }

    fn bool(&mut self) -> Result<bool, JsonError> {
        self.decoder.space()?;
        let found = self.decoder.json[self.decoder.at..].starts_with(b"true");
        self.word(if found { b"true" } else { b"false" })?;

        Ok(found)
    }

    fn word(&mut self, word: &[u8]) -> Result<(), JsonError> {
        if !self.decoder.json[self.decoder.at..].starts_with(word) {
            return Err(JsonError::Syntax);
        }
        self.decoder.at += word.len();

        Ok(())
    }

    /// Goes into the list or the object that `open` starts.
    fn enter(&mut self, open: u8) -> Result<(), JsonError> {
        self.starts(open)?;
        self.first = true;

        self.decoder.enter()
    }

    /// Whether the list or the object that `close` ends goes on, at the value that is then next.
    fn goes_on(&mut self, close: u8) -> Result<bool, JsonError> {
        let first = std::mem::replace(&mut self.first, false);
        if self.decoder.takes(close)? {
            self.decoder.level -= 1;

            return Ok(false);
        }
        if !first {
            self.decoder.expect(b',')?;
        }

        Ok(true)
    }

    /// The place in `names` of the next key of the object, or none at its end. A key that is not there is passed over
    /// with its value. `names` holds the length of each name in quotes and then the name, and the one after the name
    /// at `last` is looked at first.
    fn key(&mut self, names: &[u8], last: i64) -> Result<Option<usize>, JsonError> {
        let after = |place: usize| place + 1 + usize::from(names[place]);
        let next = usize::try_from(last).map_or(0, after);
        loop {
            if !self.goes_on(b'}')? {
                return Ok(None);
            }
            self.starts(b'"')?;
            let rest = &self.decoder.json[self.decoder.at..];
            if next < names.len() && rest.starts_with(&names[next + 1..after(next)]) {
                self.decoder.at += usize::from(names[next]);
                self.decoder.expect(b':')?;

                return Ok(Some(next));
            }
            let found = match self.decoder.string()? {
                Spelled::Same { bytes, .. } => place_of(names, bytes),
                Spelled::Changed(bytes) => place_of(names, &bytes),
            };
            self.decoder.expect(b':')?;
            if found.is_some() {
                return Ok(found);
            }
            self.decoder.value()?;
        }
    }

    fn texts(&mut self) -> Result<Vec<Text>, JsonError> {
        self.listed(Self::text)
    }

    fn listed<T>(&mut self, mut read: impl FnMut(&mut Self) -> Result<T, JsonError>) -> Result<Vec<T>, JsonError> {
        self.enter(b'[')?;
        let mut values = Vec::new();
        while self.goes_on(b']')? {
            values.push(read(self)?);
        }

        Ok(values)
    }

    /// The pointer of the `List`, the `Map` or the `Set` of the shape, as [`parse`] reads it.
    fn shaped(&mut self, shape: &[u8]) -> Result<u64, JsonError> {
        Ok(match shape {
            b"Ls" => held(List::new(self.texts()?)),
            b"Li" => held(List::new(self.listed(Self::int)?)),
            b"Lb" => held(List::new(self.listed(Self::bool)?)),
            _ => {
                let value = self.decoder.value()?;

                parse(&value, shape).map_err(|_| JsonError::Syntax)?[0]
            }
        })
    }
}

/// Where the name whose bytes are `name` stands in `names`, as [`Pull::key`] gives it.
fn place_of(names: &[u8], name: &[u8]) -> Option<usize> {
    let mut place = 0;
    while let Some(&length) = names.get(place) {
        let end = place + 1 + usize::from(length);
        if &names[place + 2..end - 1] == name {
            return Some(place);
        }
        place = end;
    }

    None
}

/// The pointer of a collection, whose holder the word becomes.
fn held<T>(collection: T) -> u64 {
    const { assert!(size_of::<T>() == size_of::<u64>(), "a collection is one pointer") };
    let collection = ManuallyDrop::new(collection);

    // SAFETY: a collection is one pointer.
    unsafe { std::mem::transmute_copy(&collection) }
}

/// Starts to read the text, which outlives what this gives: a pointer that [`sharp_json_finish`] frees.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_start(text: ManuallyDrop<Text>) -> *mut Pull<'static> {
    // SAFETY: the caller holds the text until it finishes reading it.
    let json = unsafe { std::slice::from_raw_parts(text.as_ptr(), text.len()) };
    let decoder = Decoder { maps: true, ..Decoder::new(json, DEPTH) };

    Box::into_raw(Box::new(Pull { decoder, first: false, failed: false }))
}

/// Ends the reading, and answers whether every part of the text was read and fitted.
///
/// # Safety
///
/// `pull` is what [`sharp_json_start`] gave, and nothing reads it after this.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_json_finish(pull: *mut Pull<'static>) -> bool {
    // SAFETY: the caller's contract above.
    let mut pull = unsafe { Box::from_raw(pull) };
    let _ = pull.take(|pull| {
        pull.decoder.space()?;

        if pull.decoder.at == pull.decoder.json.len() { Ok(()) } else { Err(JsonError::Syntax) }
    });

    !pull.failed
}

/// Says that a part that was read doesn't fit.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_misfit(pull: &mut Pull<'static>) -> bool {
    pull.failed = true;

    false
}

/// Whether every part that was read so far fits.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_fits(pull: &Pull<'static>) -> bool {
    !pull.failed
}

/// Whether the next value is null, which is then read.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_take_null(pull: &mut Pull<'static>) -> bool {
    let read = pull.take(|pull| {
        pull.decoder.space()?;

        Ok(pull.word(b"null").is_ok())
    });

    read.unwrap_or(false)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_take_int(pull: &mut Pull<'static>) -> i64 {
    pull.take(Pull::int).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_take_float(pull: &mut Pull<'static>) -> f64 {
    pull.take(Pull::float).unwrap_or(0.0)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_take_bool(pull: &mut Pull<'static>) -> bool {
    pull.take(Pull::bool).unwrap_or(false)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_take_text(pull: &mut Pull<'static>) -> Text {
    pull.take(Pull::text).unwrap_or_else(|| Text::new(Vec::new()))
}

/// The next value, whatever it is.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_take_any(pull: &mut Pull<'static>) -> Given {
    Given::of(pull.take(|pull| pull.decoder.value()).unwrap_or(Mixed::Null))
}

/// The next value as the collection of numbers, texts, bools or values of any type the shape names, as
/// [`crate::any::sharp_box`] takes one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_take_shape(
    pull: &mut Pull<'static>,
    shape: ManuallyDrop<Text>,
) -> ManuallyDrop<Reference> {
    let empty = || match shape.first() {
        Some(b'L') => held(List::<i64>::new(Vec::new())),
        _ => held(Keyed::new(false)),
    };
    let word = pull.take(|pull| pull.shaped(&shape)).unwrap_or_else(empty);

    // SAFETY: the word is the pointer of a collection, which is counted.
    unsafe { std::mem::transmute::<u64, ManuallyDrop<Reference>>(word) }
}

/// Goes into the list that is the next value.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_enter_list(pull: &mut Pull<'static>) -> bool {
    pull.take(|pull| pull.enter(b'[')).is_some()
}

/// Goes into the object that is the next value.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_enter_object(pull: &mut Pull<'static>) -> bool {
    pull.take(|pull| pull.enter(b'{')).is_some()
}

/// Whether the list has another value, which is then next.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_has_value(pull: &mut Pull<'static>) -> bool {
    pull.take(|pull| pull.goes_on(b']')).unwrap_or(false)
}

/// Whether the object has another key, which is then next.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_has_key(pull: &mut Pull<'static>) -> bool {
    pull.take(|pull| pull.goes_on(b'}')).unwrap_or(false)
}

/// The key that is next, whose value then is.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_take_key(pull: &mut Pull<'static>) -> Text {
    let read = pull.take(|pull| {
        let key = pull.text()?;
        pull.decoder.expect(b':')?;

        Ok(key)
    });

    read.unwrap_or_else(|| Text::new(Vec::new()))
}

/// The place in `names` of the next key, whose value is then next, or -1 at the end of the object, as [`Pull::key`]
/// finds it. `last` is the place of the key before, or -1.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_take_name(pull: &mut Pull<'static>, names: ManuallyDrop<Text>, last: i64) -> i64 {
    let found = pull.take(|pull| pull.key(&names, last)).flatten();

    found.map_or(-1, |place| place as i64)
}

#[cfg(test)]
mod tests {
    use std::mem::ManuallyDrop;

    use super::*;

    const NAMES: &[u8] = b"\x04\"id\"\x06\"name\"\x06\"tags\"";

    /// The `id`, the name and the tags of the object `json` is, read as compiled code reads them.
    fn item(json: &str) -> Option<(i64, String, usize)> {
        let json = Text::new(json.as_bytes().to_vec());
        let borrowed = || ManuallyDrop::new(json.clone());
        let pull = sharp_json_start(borrowed());
        // SAFETY: `pull` is read by nothing else, and the text outlives it.
        let reading = unsafe { &mut *pull };
        let (mut id, mut name, mut tags) = (0, String::new(), 0);
        sharp_json_enter_object(reading);
        let mut key = -1;
        loop {
            key = sharp_json_take_name(reading, ManuallyDrop::new(Text::new(NAMES.to_vec())), key);
            match key {
                0 => id = sharp_json_take_int(reading),
                5 => name = String::from_utf8_lossy(&sharp_json_take_text(reading)).into_owned(),
                12 => tags = reading.take(Pull::texts).map_or(0, |tags| tags.len()),
                _ => break,
            }
        }

        // SAFETY: nothing reads `pull` after this.
        unsafe { sharp_json_finish(pull) }.then_some((id, name, tags))
    }

    #[test]
    fn an_object_is_read_in_any_order_past_unknown_keys() {
        let read = Some((7, "é\"".to_owned(), 2));
        for json in [
            r#"{"id":7,"name":"é\"","tags":["a","b"]}"#,
            r#" { "tags" : [ "a" , "b" ] , "x": {"id": [1, {}]}, "name" : "\u00e9\"", "id" : 7 } "#,
            r#"{"id":1,"id":7,"name":"é\"","\u0074ags":["a","b"],"":null,"i":1.5e3}"#,
        ] {
            assert_eq!(item(json), read, "{json}");
        }
    }

    #[test]
    fn a_text_that_is_no_json_or_does_not_fit_is_refused() {
        for json in [
            "",
            "{",
            "[]",
            "null",
            r#"{"id":7,}"#,
            r#"{,"id":7}"#,
            r#"{"id":7 "name":"a"}"#,
            r#"{"id":"7"}"#,
            r#"{"id":7.5}"#,
            r#"{"id":07}"#,
            r#"{"id":7}x"#,
            r#"{"id"7}"#,
            r#"{"tags":["a",]}"#,
            r#"{"tags":[,"a"]}"#,
            r#"{"tags":["a"}"#,
            r#"{"tags":[1]}"#,
            r#"{"name":"a"#,
            r#"{"name":null}"#,
            r#"{"x":[1,]}"#,
            "{\"name\":\"\n\"}",
        ] {
            assert_eq!(item(json), None, "{json}");
        }
    }

    #[test]
    fn nothing_deeper_than_the_decoder_reads_is_read() {
        let nested = |depth: usize| format!(r#"{{"x":{}{}}}"#, "[".repeat(depth), "]".repeat(depth));

        assert!(item(&nested(DEPTH - 2)).is_some());
        assert!(item(&nested(DEPTH)).is_none());
    }
}
