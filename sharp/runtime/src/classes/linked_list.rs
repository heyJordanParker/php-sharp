//! ext/spl's `SplDoublyLinkedList`, `SplStack` and `SplQueue`, whose objects hold their values in the order they were
//! added at the end. A stack counts its offsets and walks from the end.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::c_void;

use super::reflection_class::taken;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Call;
use crate::names::Words;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Table;

/// `IT_MODE_DELETE`, `IT_MODE_LIFO`, and the bit PHP keeps on a stack and a queue, whose direction can't change.
const DELETE: i64 = 1;
const LIFO: i64 = 2;
const FIXED: i64 = 4;

struct Held {
    values: RefCell<VecDeque<Mixed>>,
    /// The offset from the start the walk is at, once it was rewound.
    at: Cell<Option<i64>>,
    mode: Cell<i64>,
}

impl Held {
    /// Whether it counts and walks from the end, as a stack does.
    fn lifo(&self) -> bool {
        self.mode.get() & LIFO != 0
    }

    /// Where the value of the offset is among the values, in a list of `length` of them.
    fn place(&self, offset: usize, length: usize) -> usize {
        if self.lifo() { length - 1 - offset } else { offset }
    }

    /// The value at the place, with its place as its key.
    fn entry(&self, place: i64) -> Option<(Key, Mixed)> {
        let value = self.values.borrow().get(usize::try_from(place).ok()?).cloned()?;

        Some((Key::Word(place), value))
    }

    /// The place a walk starts at.
    fn first(&self) -> i64 {
        let length = i64::try_from(self.values.borrow().len()).unwrap_or(i64::MAX);

        if self.lifo() { length - 1 } else { 0 }
    }

    /// Removes the value a walk in delete mode has left, which it took from the end it started at.
    fn remove_left(&self, from_end: bool) {
        let old = if from_end { self.values.borrow_mut().pop_back() } else { self.values.borrow_mut().pop_front() };
        drop(old);
    }

    /// PHP's one step of the walk, to the end of the list where `back` is set.
    fn step(&self, back: bool) {
        let Some(at) = self.at.get().filter(|at| self.entry(*at).is_some()) else {
            return;
        };
        let delete = self.mode.get() & DELETE != 0;
        if delete {
            self.remove_left(back);
        }
        let next = match (back, delete) {
            (true, _) => at - 1,
            (false, true) => at,
            (false, false) => at + 1,
        };
        self.at.set(Some(next));
    }
}

static LIST: Table = Table::built_in::<Held>();
static STACK: Table = Table::built_in::<Held>();
static QUEUE: Table = Table::built_in::<Held>();

/// A copy of the list, which holds the same values.
pub(crate) fn cloned(object: &Reference) -> Option<Mixed> {
    let table = [&LIST, &STACK, &QUEUE].into_iter().find(|table| object.held_by::<Held>(table).is_some())?;
    let held = object.held_by::<Held>(table)?;
    let copy = Held { values: held.values.clone(), at: held.at.clone(), mode: held.mode.clone() };

    Some(Mixed::Object(Reference::built_in(table, copy)))
}

const METHODS: [(&[u8], Call); 22] = [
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
    (b"prev", prev),
    (b"setIteratorMode", set_iterator_mode),
    (b"getIteratorMode", get_iterator_mode),
    (b"__serialize", serialized),
];

pub(crate) static LIST_CLASS: BuiltIn =
    BuiltIn { name: b"SplDoublyLinkedList", table: &LIST, make: construct_list, methods: &METHODS, statics: &[] };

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

    let delete = held.mode.get() & DELETE != 0;
    if delete && from > 0 {
        held.remove_left(held.lifo());
    }
    let steps = if delete { 0 } else { i64::try_from(from).unwrap_or(i64::MAX) };
    let place = if held.lifo() { held.first() - steps } else { steps };

    Some(held.entry(place).map(|(key, value)| (from + 1, Some(key), value)))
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

fn made(table: &'static Table, mode: i64) -> Words {
    let held = Held { values: RefCell::default(), at: Cell::new(None), mode: Cell::new(mode) };

    Words::new(Mixed::Object(Reference::built_in(table, held)))
}

unsafe extern "C" fn construct_list(_: *const c_void, _: *const Words, _: usize) -> Words {
    made(&LIST, 0)
}

unsafe extern "C" fn construct_stack(_: *const c_void, _: *const Words, _: usize) -> Words {
    made(&STACK, FIXED | LIFO)
}

unsafe extern "C" fn construct_queue(_: *const c_void, _: *const Words, _: usize) -> Words {
    made(&QUEUE, FIXED)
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
        held.at.set(Some(held.first()));

        Mixed::Null
    })
}

unsafe extern "C" fn next(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        held.step(held.lifo());

        Mixed::Null
    })
}

unsafe extern "C" fn prev(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        held.step(!held.lifo());

        Mixed::Null
    })
}

unsafe extern "C" fn valid(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Bool(held.at.get().and_then(|at| held.entry(at)).is_some()))
}

unsafe extern "C" fn current(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| held.at.get().and_then(|at| held.entry(at)).map_or(Mixed::Null, |found| found.1))
}

unsafe extern "C" fn key(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Int(held.at.get().unwrap_or(0)))
}

unsafe extern "C" fn set_iterator_mode(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        let Some(Mixed::Int(wanted)) = values.first() else {
            let given = values.first().map_or_else(|| "null".to_owned(), names::type_name);
            let message = format!(
                "SplDoublyLinkedList::setIteratorMode(): Argument #1 ($mode) must be of type int, {given} given"
            );

            return thrown(b"typeerror", &message);
        };
        let mode = held.mode.get();
        if mode & FIXED != 0 && mode & LIFO != wanted & LIFO {
            let message = "Iterators' LIFO/FIFO modes for SplStack/SplQueue objects are frozen";

            return thrown(b"runtimeexception", message);
        }
        held.mode.set(wanted & (DELETE | LIFO) | mode & FIXED);

        Mixed::Int(held.mode.get())
    })
}

/// PHP's `__serialize`: the mode, the values, then the properties, which a list has none of.
unsafe extern "C" fn serialized(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        let values = held.values.borrow().iter().cloned().collect::<Vec<_>>();
        let values = Mixed::Array(Array::from(values));

        Mixed::Array(Array::from(vec![Mixed::Int(held.mode.get()), values, Mixed::Array(Array::new())]))
    })
}

unsafe extern "C" fn get_iterator_mode(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Int(held.mode.get()))
}
