//! ext/spl's `AppendIterator`, which walks each iterator appended to it, one after the other.

use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::c_void;

use super::reflection_class::passed;
use super::reflection_class::taken;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

#[derive(Default)]
struct Held {
    iterators: RefCell<Vec<Mixed>>,
    /// The place of the iterator the walk is in.
    at: Cell<usize>,
    /// The key and the value the walk is at, or none past the last.
    entry: RefCell<Option<(Mixed, Mixed)>>,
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
    fn inner(&self) -> Option<Mixed> {
        self.iterators.borrow().get(self.at.get()).cloned()
    }

    /// Reads the entry the walk is at, past every iterator that has none left.
    fn fetch(&self) {
        let found = loop {
            let Some(inner) = self.inner() else {
                break None;
            };
            let Some(valid) = ask(&inner, b"valid") else {
                break None;
            };
            if valid.to_bool() {
                break ask(&inner, b"current").and_then(|value| Some((ask(&inner, b"key")?, value)));
            }
            self.at.set(self.at.get() + 1);
            if let Some(next) = self.inner()
                && ask(&next, b"rewind").is_none()
            {
                break None;
            }
        };
        let old = self.entry.replace(found);
        drop(old);
    }

    /// Starts the walk at the iterator of the place.
    fn start(&self, at: usize) {
        self.at.set(at);
        if let Some(inner) = self.inner()
            && ask(&inner, b"rewind").is_none()
        {
            return;
        }
        self.fetch();
    }
}

static TABLE: Table = Table::built_in::<Held>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: b"AppendIterator",
    table: &TABLE,
    make: construct,
    methods: &[
        (b"append", append),
        (b"rewind", rewind),
        (b"valid", valid),
        (b"current", current),
        (b"key", key),
        (b"next", next),
        (b"getInnerIterator", get_inner_iterator),
        (b"getIteratorIndex", get_iterator_index),
        (b"__call", forwarded),
    ],
    statics: &[],
};

/// Calls `answer` with what the object holds, and the values the call passes.
fn method(arguments: *const Words, count: usize, answer: impl FnOnce(&Held, Vec<Mixed>) -> Mixed) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let mut values = taken(unsafe { passed(arguments, count) }).into_iter();
    let Some(Mixed::Object(object)) = values.next() else {
        panic!("a method of AppendIterator runs on its object");
    };
    let Some(held) = object.held_by::<Held>(&TABLE) else {
        panic!("a method of AppendIterator runs on its object");
    };

    Words::new(answer(held, values.collect()))
}

unsafe extern "C" fn construct(_: *const c_void, _: *const Words, _: usize) -> Words {
    Words::new(Mixed::Object(Reference::built_in(&TABLE, Held::default())))
}

unsafe extern "C" fn append(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        let Some(iterator) = values.into_iter().next() else {
            return Mixed::Null;
        };
        held.iterators.borrow_mut().push(iterator);
        // A walk that is past the last iterator goes on with the one appended.
        if held.entry.borrow().is_none() {
            let last = held.iterators.borrow().len() - 1;
            held.start(last);
        }

        Mixed::Null
    })
}

unsafe extern "C" fn rewind(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        held.start(0);

        Mixed::Null
    })
}

unsafe extern "C" fn next(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        if let Some(inner) = held.inner()
            && ask(&inner, b"next").is_some()
        {
            held.fetch();
        }

        Mixed::Null
    })
}

unsafe extern "C" fn valid(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Bool(held.entry.borrow().is_some()))
}

unsafe extern "C" fn current(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| held.entry.borrow().as_ref().map_or(Mixed::Null, |entry| entry.1.clone()))
}

unsafe extern "C" fn key(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| held.entry.borrow().as_ref().map_or(Mixed::Null, |entry| entry.0.clone()))
}

unsafe extern "C" fn get_inner_iterator(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| held.inner().unwrap_or(Mixed::Null))
}

unsafe extern "C" fn get_iterator_index(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| match held.inner() {
        Some(_) => Mixed::Int(held.at.get() as i64),
        None => Mixed::Null,
    })
}

unsafe extern "C" fn forwarded(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        held.inner().map_or(Mixed::Null, |inner| super::recursive_iterator::forward(&inner, values))
    })
}
