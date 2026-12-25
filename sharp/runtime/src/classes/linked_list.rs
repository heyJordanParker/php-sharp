//! ext/spl's `SplDoublyLinkedList`, `SplStack` and `SplQueue`, whose objects hold their values in the order they were
//! added at the end. A stack counts its offsets and walks from the end.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::c_void;

use super::reflection_class::taken;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Call;
use crate::names::Words;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Table;

struct Held {
    values: RefCell<VecDeque<Mixed>>,
    /// How many steps the walk has made.
    at: Cell<usize>,
    /// Whether it counts and walks from the end, as a stack does.
    lifo: bool,
}

impl Held {
    /// Where the value of the offset is among the values, in a list of `length` of them.
    fn place(&self, offset: usize, length: usize) -> usize {
        if self.lifo { length - 1 - offset } else { offset }
    }

    /// The entry the walk reaches after `steps` of them.
    fn entry(&self, steps: usize) -> Option<(Key, Mixed)> {
        let values = self.values.borrow();
        let place = (steps < values.len()).then(|| self.place(steps, values.len()))?;

        Some((Key::Word(i64::try_from(place).unwrap_or(i64::MAX)), values[place].clone()))
    }
}

static LIST: Table = Table::built_in::<Held>();
static STACK: Table = Table::built_in::<Held>();
static QUEUE: Table = Table::built_in::<Held>();

const METHODS: [(&[u8], Call); 18] = [
    (b"push", push),
    (b"pop", pop),
    (b"unshift", unshift),
    (b"shift", shift),
    (b"top", top),
    (b"bottom", bottom),
    (b"add", add),
    (b"count", count),
    (b"isEmpty", is_empty),
    (b"offsetExists", offset_exists),
    (b"offsetGet", offset_get),
    (b"offsetSet", offset_set),
    (b"offsetUnset", offset_unset),
    (b"rewind", rewind),
    (b"next", next),
    (b"valid", valid),
    (b"current", current),
    (b"key", key),
];

pub(crate) static LIST_CLASS: BuiltIn = BuiltIn {
    name: b"SplDoublyLinkedList",
    table: &LIST,
    make: construct_list,
    methods: &METHODS,
    statics: &[],
};

pub(crate) static STACK_CLASS: BuiltIn =
    BuiltIn { name: b"SplStack", table: &STACK, make: construct_stack, methods: &METHODS, statics: &[] };

pub(crate) static QUEUE_CLASS: BuiltIn =
    BuiltIn { name: b"SplQueue", table: &QUEUE, make: construct_queue, methods: &METHODS, statics: &[] };

/// The methods a queue has besides a list's.
pub(crate) const QUEUE_METHODS: [(&[u8], Call); 2] = [(b"enqueue", push), (b"dequeue", shift)];

fn held_of(object: &Reference) -> Option<&Held> {
    let list = || object.held_by::<Held>(&LIST);

    list().or_else(|| object.held_by::<Held>(&STACK)).or_else(|| object.held_by::<Held>(&QUEUE))
}

/// What a `foreach` of a list reaches after `from` steps, where the object is one.
pub(crate) fn walked(object: &Reference, from: usize) -> Option<Option<(usize, Option<Key>, Mixed)>> {
    let held = held_of(object)?;

    Some(held.entry(from).map(|(key, value)| (from + 1, Some(key), value)))
}

/// Calls `answer` with what the object holds, and the values the call passes.
fn method(arguments: *const Words, count: usize, answer: impl FnOnce(&Held, Vec<Mixed>) -> Mixed) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let words = unsafe { std::slice::from_raw_parts(arguments, count) };
    let mut values = taken(words).into_iter();
    let Some(Mixed::Object(object)) = values.next() else {
        panic!("a method of a list runs on its object");
    };
    let Some(held) = held_of(&object) else {
        panic!("a method of a list runs on its object");
    };

    Words::new(answer(held, values.collect()))
}

/// Throws the exception, and gives the null the call then has.
fn thrown(class: &[u8], message: &str) -> Mixed {
    assert!(names::raise(class, message), "{message}");

    Mixed::Null
}

/// The offset the value names, where the list has one of them below `limit`, and PHP's exception for any other.
fn offset(value: Option<&Mixed>, limit: usize, method: &str) -> Option<usize> {
    let offset = match value {
        Some(Mixed::Int(offset)) => Some(*offset),
        Some(Mixed::Float(offset)) => Some(*offset as i64),
        Some(Mixed::Bool(offset)) => Some(i64::from(*offset)),
        Some(Mixed::String(offset)) => std::str::from_utf8(offset).ok().and_then(|offset| offset.parse().ok()),
        _ => None,
    };
    let found = offset.and_then(|offset| usize::try_from(offset).ok()).filter(|offset| *offset < limit);
    if found.is_none() {
        let message = format!("SplDoublyLinkedList::{method}(): Argument #1 ($index) is out of range");
        thrown(b"outofrangeexception", &message);
    }

    found
}

fn made(table: &'static Table, lifo: bool) -> Words {
    let held = Held { values: RefCell::default(), at: Cell::new(0), lifo };

    Words::new(Mixed::Object(Reference::built_in(table, held)))
}

unsafe extern "C" fn construct_list(_: *const c_void, _: *const Words, _: usize) -> Words {
    made(&LIST, false)
}

unsafe extern "C" fn construct_stack(_: *const c_void, _: *const Words, _: usize) -> Words {
    made(&STACK, true)
}

unsafe extern "C" fn construct_queue(_: *const c_void, _: *const Words, _: usize) -> Words {
    made(&QUEUE, false)
}

unsafe extern "C" fn push(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, mut values| {
        held.values.borrow_mut().push_back(values.pop().unwrap_or(Mixed::Null));

        Mixed::Null
    })
}

unsafe extern "C" fn unshift(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, mut values| {
        held.values.borrow_mut().push_front(values.pop().unwrap_or(Mixed::Null));

        Mixed::Null
    })
}

unsafe extern "C" fn pop(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        let value = held.values.borrow_mut().pop_back();

        value.unwrap_or_else(|| thrown(b"runtimeexception", "Can't pop from an empty datastructure"))
    })
}

unsafe extern "C" fn shift(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        let value = held.values.borrow_mut().pop_front();

        value.unwrap_or_else(|| thrown(b"runtimeexception", "Can't shift from an empty datastructure"))
    })
}

/// The value at one end, or PHP's exception where the list has none.
fn peeked(value: Option<Mixed>) -> Mixed {
    value.unwrap_or_else(|| thrown(b"runtimeexception", "Can't peek at an empty datastructure"))
}

unsafe extern "C" fn top(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        let value = held.values.borrow().back().cloned();

        peeked(value)
    })
}

unsafe extern "C" fn bottom(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        let value = held.values.borrow().front().cloned();

        peeked(value)
    })
}

unsafe extern "C" fn add(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, mut values| {
        let value = values.pop().unwrap_or(Mixed::Null);
        let length = held.values.borrow().len();
        if let Some(at) = offset(values.first(), length + 1, "add") {
            let place = if at == length { length } else { held.place(at, length) };
            held.values.borrow_mut().insert(place, value);
        }

        Mixed::Null
    })
}

unsafe extern "C" fn count(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    method(arguments, length, |held, _| Mixed::Int(i64::try_from(held.values.borrow().len()).unwrap_or(i64::MAX)))
}

unsafe extern "C" fn is_empty(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Bool(held.values.borrow().is_empty()))
}

unsafe extern "C" fn offset_exists(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        let length = held.values.borrow().len();
        let found = match values.first() {
            Some(Mixed::Int(at)) => usize::try_from(*at).is_ok_and(|at| at < length),
            _ => false,
        };

        Mixed::Bool(found)
    })
}

unsafe extern "C" fn offset_get(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        let length = held.values.borrow().len();
        let at = offset(values.first(), length, "offsetGet");

        at.map_or(Mixed::Null, |at| held.values.borrow()[held.place(at, length)].clone())
    })
}

unsafe extern "C" fn offset_set(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, mut values| {
        let value = values.pop().unwrap_or(Mixed::Null);
        if matches!(values.first(), None | Some(Mixed::Null)) {
            held.values.borrow_mut().push_back(value);

            return Mixed::Null;
        }
        let length = held.values.borrow().len();
        if let Some(at) = offset(values.first(), length, "offsetSet") {
            // The old value goes once the list is no longer borrowed, since that may run code of the program.
            let old = std::mem::replace(&mut held.values.borrow_mut()[held.place(at, length)], value);
            drop(old);
        }

        Mixed::Null
    })
}

unsafe extern "C" fn offset_unset(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        let length = held.values.borrow().len();
        if let Some(at) = offset(values.first(), length, "offsetUnset") {
            let old = held.values.borrow_mut().remove(held.place(at, length));
            drop(old);
        }

        Mixed::Null
    })
}

unsafe extern "C" fn rewind(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        held.at.set(0);

        Mixed::Null
    })
}

unsafe extern "C" fn next(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        held.at.set(held.at.get().saturating_add(1));

        Mixed::Null
    })
}

unsafe extern "C" fn valid(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Bool(held.entry(held.at.get()).is_some()))
}

unsafe extern "C" fn current(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| held.entry(held.at.get()).map_or(Mixed::Null, |found| found.1))
}

unsafe extern "C" fn key(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        held.entry(held.at.get()).map_or(Mixed::Null, |found| crate::compiled::key_value(&found.0))
    })
}
