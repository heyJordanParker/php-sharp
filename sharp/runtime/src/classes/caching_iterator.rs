//! ext/spl's `CachingIterator`, which reads its inner iterator one entry ahead, so it says whether one follows.

use std::cell::RefCell;
use std::ffi::c_void;

use super::reflection_class::passed;
use super::reflection_class::taken;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;
use crate::value::Text;

const CALL_TOSTRING: i64 = 1;
const TOSTRING_USE_KEY: i64 = 2;
const TOSTRING_USE_CURRENT: i64 = 4;
const TOSTRING_USE_INNER: i64 = 8;
const FULL_CACHE: i64 = 0x100;

/// The entry the walk is at, with the text `CALL_TOSTRING` took of it as it read it.
struct Entry {
    key: Mixed,
    value: Mixed,
    text: Vec<u8>,
}

struct Held {
    inner: Mixed,
    flags: i64,
    entry: RefCell<Option<Entry>>,
    /// Every entry read, by its key, under `FULL_CACHE`.
    cache: RefCell<Array>,
}

/// Calls the iterator's method, or none where a call before it threw.
fn ask(iterator: &Mixed, method: &[u8]) -> Option<Mixed> {
    if crate::throw::throwing() {
        return None;
    }
    let answer = names::invoke_method(method, vec![iterator.clone()], &names::class_of(iterator, b""));

    (!crate::throw::throwing()).then_some(answer)
}

impl Held {
    fn read(&self) -> Option<Entry> {
        if !ask(&self.inner, b"valid")?.to_bool() {
            return None;
        }
        let value = ask(&self.inner, b"current")?;
        let key = ask(&self.inner, b"key")?;
        if self.flags & FULL_CACHE != 0 {
            self.cache.borrow_mut().insert(crate::compiled::key(&key), value.clone());
        }
        let text = if self.flags & CALL_TOSTRING != 0 { crate::compiled::text(&value).to_vec() } else { Vec::new() };
        ask(&self.inner, b"next")?;

        Some(Entry { key, value, text })
    }

    fn fetch(&self) {
        let found = self.read();
        let old = self.entry.replace(found);
        drop(old);
    }
}

static TABLE: Table = Table::built_in::<Held>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: b"CachingIterator",
    table: &TABLE,
    make: construct,
    methods: &[
        (b"rewind", rewind),
        (b"valid", valid),
        (b"current", current),
        (b"key", key),
        (b"next", next),
        (b"hasNext", has_next),
        (b"__toString", to_string),
        (b"getCache", get_cache),
        (b"getFlags", get_flags),
        (b"getInnerIterator", get_inner_iterator),
        (b"__call", forwarded),
    ],
    statics: &[],
};

/// Throws the exception, and gives the null the call then has.
fn thrown(class: &[u8], message: &str) -> Mixed {
    assert!(names::raise(class, message), "{message}");

    Mixed::Null
}

/// Calls `answer` with what the object holds, and the values the call passes.
fn method(arguments: *const Words, count: usize, answer: impl FnOnce(&Held, Vec<Mixed>) -> Mixed) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let mut values = taken(unsafe { passed(arguments, count) }).into_iter();
    let Some(Mixed::Object(object)) = values.next() else {
        panic!("a method of CachingIterator runs on its object");
    };
    let Some(held) = object.held_by::<Held>(&TABLE) else {
        panic!("a method of CachingIterator runs on its object");
    };

    Words::new(answer(held, values.collect()))
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let mut given = taken(unsafe { passed(arguments, count) }).into_iter();
    let inner = given.next().unwrap_or(Mixed::Null);
    if !names::is_a(&inner, b"Iterator") {
        let held = names::type_name(&inner);
        let message =
            format!("CachingIterator::__construct(): Argument #1 ($iterator) must be of type Iterator, {held} given");
        thrown(b"typeerror", &message);

        return Words::default();
    }
    let flags = match given.next() {
        Some(Mixed::Int(flags)) => flags,
        _ => CALL_TOSTRING,
    };
    let held = Held { inner, flags, entry: RefCell::new(None), cache: RefCell::new(Array::new()) };

    Words::new(Mixed::Object(Reference::built_in(&TABLE, held)))
}

unsafe extern "C" fn rewind(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        let old = held.cache.replace(Array::new());
        drop(old);
        if ask(&held.inner, b"rewind").is_some() {
            held.fetch();
        }

        Mixed::Null
    })
}

unsafe extern "C" fn next(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        held.fetch();

        Mixed::Null
    })
}

unsafe extern "C" fn valid(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Bool(held.entry.borrow().is_some()))
}

unsafe extern "C" fn current(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| held.entry.borrow().as_ref().map_or(Mixed::Null, |entry| entry.value.clone()))
}

unsafe extern "C" fn key(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| held.entry.borrow().as_ref().map_or(Mixed::Null, |entry| entry.key.clone()))
}

unsafe extern "C" fn has_next(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Bool(ask(&held.inner, b"valid").is_some_and(|valid| valid.to_bool())))
}

unsafe extern "C" fn to_string(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        let asked = CALL_TOSTRING | TOSTRING_USE_KEY | TOSTRING_USE_CURRENT | TOSTRING_USE_INNER;
        if held.flags & asked == 0 {
            let message = "CachingIterator does not fetch string value (see CachingIterator::__construct)";

            return thrown(b"badmethodcallexception", message);
        }
        if held.flags & TOSTRING_USE_INNER != 0 {
            return Mixed::String(Text::new(crate::compiled::text(&held.inner).to_vec()));
        }
        let entry = held.entry.borrow();
        let text = entry.as_ref().map_or_else(Vec::new, |entry| match held.flags {
            flags if flags & TOSTRING_USE_KEY != 0 => crate::compiled::text(&entry.key).to_vec(),
            flags if flags & TOSTRING_USE_CURRENT != 0 => crate::compiled::text(&entry.value).to_vec(),
            _ => entry.text.clone(),
        });

        Mixed::String(Text::new(text))
    })
}

unsafe extern "C" fn get_cache(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        if held.flags & FULL_CACHE == 0 {
            let message = "CachingIterator does not use a full cache (see CachingIterator::__construct)";

            return thrown(b"badmethodcallexception", message);
        }

        Mixed::Array(held.cache.borrow().clone())
    })
}

unsafe extern "C" fn get_flags(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Int(held.flags))
}

unsafe extern "C" fn get_inner_iterator(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| held.inner.clone())
}

unsafe extern "C" fn forwarded(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| super::recursive_iterator::forward(&held.inner, values))
}
