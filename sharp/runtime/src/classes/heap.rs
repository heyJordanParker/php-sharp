//! ext/spl's `SplMinHeap`, `SplMaxHeap` and `SplPriorityQueue`, whose objects hold a binary heap, which PHP's own
//! steps keep, so equal entries leave it in PHP's order.

use std::cell::Cell;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::ffi::c_void;

use super::reflection_class::passed;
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
use crate::value::Text;

/// `EXTR_DATA`, `EXTR_PRIORITY`, and both of them.
const DATA: i64 = 1;
const PRIORITY: i64 = 2;
const BOTH: i64 = 3;

/// A value, with the priority a queue orders it by. A heap orders it by itself.
#[derive(Clone)]
struct Entry {
    data: Mixed,
    priority: Mixed,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Min,
    Max,
    Queue,
}

struct Held {
    kind: Kind,
    entries: RefCell<Vec<Entry>>,
    /// What a queue gives of an entry.
    flags: Cell<i64>,
}

impl Held {
    /// How far above the second the first belongs.
    fn order(&self, one: &Entry, other: &Entry) -> Ordering {
        match self.kind {
            Kind::Max => one.data.compare(&other.data),
            Kind::Min => other.data.compare(&one.data),
            Kind::Queue => one.priority.compare(&other.priority),
        }
    }

    /// `spl_ptr_heap_insert`, which sifts the entry up.
    fn insert(&self, entry: Entry) {
        let mut entries = self.entries.borrow_mut();
        let mut at = entries.len();
        entries.push(entry);
        while at > 0 && self.order(&entries[(at - 1) / 2], &entries[at]) == Ordering::Less {
            entries.swap(at, (at - 1) / 2);
            at = (at - 1) / 2;
        }
    }

    /// `spl_ptr_heap_delete_top`, which sifts the last entry down from the top.
    fn delete_top(&self) -> Option<Entry> {
        let mut entries = self.entries.borrow_mut();
        let limit = entries.len().checked_sub(1)? / 2;
        let bottom = entries.pop()?;
        if entries.is_empty() {
            return Some(bottom);
        }
        let mut hole = 0;
        while hole < limit {
            let mut child = hole * 2 + 1;
            if child != entries.len()
                && entries.get(child + 1).is_some_and(|next| self.order(next, &entries[child]) == Ordering::Greater)
            {
                child += 1;
            }
            if self.order(&bottom, &entries[child]) != Ordering::Less {
                break;
            }
            entries.swap(hole, child);
            hole = child;
        }

        Some(std::mem::replace(&mut entries[hole], bottom))
    }

    /// What a call gives of an entry.
    fn given(&self, entry: Entry) -> Mixed {
        match self.flags.get() {
            _ if self.kind != Kind::Queue => entry.data,
            DATA => entry.data,
            PRIORITY => entry.priority,
            _ => Mixed::Array(pair(entry)),
        }
    }

    fn top(&self) -> Option<Mixed> {
        let top = self.entries.borrow().first().cloned();

        top.map(|entry| self.given(entry))
    }

    fn length(&self) -> usize {
        self.entries.borrow().len()
    }
}

fn pair(entry: Entry) -> Array {
    let mut pair = Array::new();
    pair.insert(Key::Text(Text::new(b"data".to_vec())), entry.data);
    pair.insert(Key::Text(Text::new(b"priority".to_vec())), entry.priority);

    pair
}

static MIN: Table = Table::built_in::<Held>();
static MAX: Table = Table::built_in::<Held>();
static QUEUE: Table = Table::built_in::<Held>();

const HEAP_METHODS: [(&[u8], Call); 13] = [
    (b"insert", insert),
    (b"extract", extract),
    (b"top", top),
    (b"count", count),
    (b"isEmpty", is_empty),
    (b"rewind", rewind),
    (b"current", current),
    (b"key", key),
    (b"next", next),
    (b"valid", valid),
    (b"recoverFromCorruption", recover),
    (b"isCorrupted", is_corrupted),
    (b"__serialize", serialized),
];

pub(crate) static MIN_CLASS: BuiltIn =
    BuiltIn { name: b"SplMinHeap", table: &MIN, make: construct_min, methods: &HEAP_METHODS, statics: &[] };

pub(crate) static MAX_CLASS: BuiltIn =
    BuiltIn { name: b"SplMaxHeap", table: &MAX, make: construct_max, methods: &HEAP_METHODS, statics: &[] };

pub(crate) static QUEUE_CLASS: BuiltIn =
    BuiltIn { name: b"SplPriorityQueue", table: &QUEUE, make: construct_queue, methods: &HEAP_METHODS, statics: &[] };

/// The methods a queue has besides a heap's.
pub(crate) const QUEUE_METHODS: [(&[u8], Call); 2] =
    [(b"setExtractFlags", set_extract_flags), (b"getExtractFlags", get_extract_flags)];

fn held_of(object: &Reference) -> Option<&Held> {
    let min = || object.held_by::<Held>(&MIN);

    min().or_else(|| object.held_by::<Held>(&MAX)).or_else(|| object.held_by::<Held>(&QUEUE))
}

/// What a `foreach` reaches after `from` steps, where the object is a heap or a queue. Each step takes the top away.
pub(crate) fn walked(object: &Reference, from: usize) -> Option<Option<(usize, Option<Key>, Mixed)>> {
    let held = held_of(object)?;
    if from > 0 {
        drop(held.delete_top());
    }
    let left = held.length() as i64;

    Some(held.top().map(|value| (from + 1, Some(Key::Word(left - 1)), value)))
}

/// Throws the exception, and gives the null the call then has.
fn thrown(class: &[u8], message: &str) -> Mixed {
    assert!(names::raise(class, message), "{message}");

    Mixed::Null
}

fn made(table: &'static Table, kind: Kind) -> Words {
    let held = Held { kind, entries: RefCell::new(Vec::new()), flags: Cell::new(i64::from(kind == Kind::Queue)) };

    Words::new(Mixed::Object(Reference::built_in(table, held)))
}

/// Calls `answer` with what the object holds, and the values the call passes.
fn method(arguments: *const Words, count: usize, answer: impl FnOnce(&Held, Vec<Mixed>) -> Mixed) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let mut values = taken(unsafe { passed(arguments, count) }).into_iter();
    let Some(Mixed::Object(object)) = values.next() else {
        panic!("a method of a heap runs on its object");
    };
    let Some(held) = held_of(&object) else {
        panic!("a method of a heap runs on its object");
    };

    Words::new(answer(held, values.collect()))
}

unsafe extern "C" fn construct_min(_: *const c_void, _: *const Words, _: usize) -> Words {
    made(&MIN, Kind::Min)
}

unsafe extern "C" fn construct_max(_: *const c_void, _: *const Words, _: usize) -> Words {
    made(&MAX, Kind::Max)
}

unsafe extern "C" fn construct_queue(_: *const c_void, _: *const Words, _: usize) -> Words {
    made(&QUEUE, Kind::Queue)
}

unsafe extern "C" fn insert(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        let mut values = values.into_iter();
        let data = values.next().unwrap_or(Mixed::Null);
        held.insert(Entry { data, priority: values.next().unwrap_or(Mixed::Null) });

        Mixed::Bool(true)
    })
}

unsafe extern "C" fn extract(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        held.delete_top()
            .map_or_else(|| thrown(b"runtimeexception", "Can't extract from an empty heap"), |entry| held.given(entry))
    })
}

unsafe extern "C" fn top(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        held.top().unwrap_or_else(|| thrown(b"runtimeexception", "Can't peek at an empty heap"))
    })
}

unsafe extern "C" fn count(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    method(arguments, length, |held, _| Mixed::Int(held.length() as i64))
}

unsafe extern "C" fn is_empty(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Bool(held.length() == 0))
}

unsafe extern "C" fn rewind(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |_, _| Mixed::Null)
}

unsafe extern "C" fn current(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| held.top().unwrap_or(Mixed::Null))
}

unsafe extern "C" fn key(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Int(held.length() as i64 - 1))
}

unsafe extern "C" fn next(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        drop(held.delete_top());

        Mixed::Null
    })
}

unsafe extern "C" fn valid(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Bool(held.length() > 0))
}

/// Nothing corrupts a heap here, since no class extends one.
unsafe extern "C" fn recover(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |_, _| Mixed::Bool(true))
}

unsafe extern "C" fn is_corrupted(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |_, _| Mixed::Bool(false))
}

unsafe extern "C" fn set_extract_flags(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        let flags = values.first().map_or(0, |flags| match flags {
            Mixed::Int(flags) => *flags & BOTH,
            _ => 0,
        });
        if flags == 0 {
            return thrown(b"runtimeexception", "Must specify at least one extract flag");
        }
        held.flags.set(flags);

        Mixed::Int(flags)
    })
}

unsafe extern "C" fn get_extract_flags(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Int(held.flags.get()))
}

/// PHP's `__serialize`: the properties, and the flags with the entries as the heap holds them.
unsafe extern "C" fn serialized(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        let entries = held.entries.borrow().clone().into_iter().map(|entry| match held.kind {
            Kind::Queue => Mixed::Array(pair(entry)),
            Kind::Min | Kind::Max => entry.data,
        });
        let mut state = Array::new();
        state.insert(Key::Text(Text::new(b"flags".to_vec())), Mixed::Int(held.flags.get()));
        state.insert(Key::Text(Text::new(b"heap_elements".to_vec())), Mixed::Array(Array::list(entries)));

        Mixed::Array(Array::from(vec![Mixed::Array(Array::new()), Mixed::Array(state)]))
    })
}
