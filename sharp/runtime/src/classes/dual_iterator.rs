//! ext/spl's iterators over another: `IteratorIterator`, `CallbackFilterIterator`, `LimitIterator`,
//! `InfiniteIterator`, `NoRewindIterator` and `EmptyIterator`. All but the last two keep the entry they are at, which
//! they read from the inner iterator once, as PHP's `spl_dual_it` does.

use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::c_void;

use super::reflection_class::passed;
use super::reflection_class::taken;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Call;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Each,
    Filtered,
    Branching,
    Limited,
    Infinite,
    Unrewound,
}

struct Held {
    kind: Kind,
    inner: Mixed,
    /// The key and the value the iterator is at, or none past the last.
    entry: RefCell<Option<(Mixed, Mixed)>>,
    /// How many entries of the inner iterator are before the one it is at.
    position: Cell<i64>,
    offset: i64,
    limit: i64,
    accept: Mixed,
}

impl Held {
    /// Calls the inner iterator's method, or none where a call before it threw.
    fn ask(&self, method: &[u8]) -> Option<Mixed> {
        if crate::throw::throwing() {
            return None;
        }
        let class = names::class_of(&self.inner, b"");
        let answer = names::invoke_method(method, vec![self.inner.clone()], &class);

        (!crate::throw::throwing()).then_some(answer)
    }

    fn valid(&self) -> bool {
        self.ask(b"valid").is_some_and(|valid| valid.to_bool())
    }

    /// Reads the inner iterator's entry, and keeps what a filter accepts.
    fn fetch(&self) {
        let read = || {
            if !self.valid() {
                return None;
            }
            let value = self.ask(b"current")?;

            Some((self.ask(b"key")?, value))
        };
        let mut found = read();
        while matches!(self.kind, Kind::Filtered | Kind::Branching)
            && let Some((key, value)) = &found
            && !self.accepted(value, key)
        {
            found = self.ask(b"next").and_then(|_| read());
        }
        let old = self.entry.replace(found);
        drop(old);
    }

    /// What the filter's callback says of the entry, and true where it threw, which ends the walk.
    fn accepted(&self, value: &Mixed, key: &Mixed) -> bool {
        let arguments = vec![value.clone(), key.clone(), self.inner.clone()];
        let answer = names::call_value(&self.accept, arguments);

        crate::throw::throwing() || answer.is_some_and(|answer| answer.to_bool())
    }

    /// Whether the position is past the last one a limit lets through.
    fn past(&self) -> bool {
        self.limit != -1 && self.position.get() >= self.offset.saturating_add(self.limit)
    }

    fn rewind(&self) {
        self.position.set(0);
        if self.ask(b"rewind").is_none() {
            return;
        }
        while self.position.get() < self.offset && self.valid() && self.ask(b"next").is_some() {
            self.position.set(self.position.get() + 1);
        }
        self.fetch();
    }

    fn next(&self) {
        let old = self.entry.take();
        drop(old);
        if self.ask(b"next").is_none() {
            return;
        }
        self.position.set(self.position.get() + 1);
        if self.past() {
            return;
        }
        if self.kind == Kind::Infinite && !self.valid() && self.ask(b"rewind").is_none() {
            return;
        }
        self.fetch();
    }
}

static EACH: Table = Table::built_in::<Held>();
static FILTERED: Table = Table::built_in::<Held>();
static BRANCHING: Table = Table::built_in::<Held>();
static LIMITED: Table = Table::built_in::<Held>();
static INFINITE: Table = Table::built_in::<Held>();
static UNREWOUND: Table = Table::built_in::<Held>();
static EMPTY: Table = Table::built_in::<()>();

const METHODS: [(&[u8], Call); 8] = [
    (b"rewind", rewind),
    (b"valid", valid),
    (b"current", current),
    (b"key", key),
    (b"next", next),
    (b"getInnerIterator", get_inner_iterator),
    (b"getPosition", get_position),
    (b"__call", forwarded),
];

pub(crate) static EACH_CLASS: BuiltIn =
    BuiltIn { name: b"IteratorIterator", table: &EACH, make: construct_each, methods: &METHODS, statics: &[] };

pub(crate) static FILTERED_CLASS: BuiltIn = BuiltIn {
    name: b"CallbackFilterIterator",
    table: &FILTERED,
    make: construct_filtered,
    methods: &METHODS,
    statics: &[],
};

/// A `CallbackFilterIterator` over a `RecursiveIterator`, which filters the children it gives too.
pub(crate) static BRANCHING_CLASS: BuiltIn = BuiltIn {
    name: b"RecursiveCallbackFilterIterator",
    table: &BRANCHING,
    make: construct_branching,
    methods: &METHODS,
    statics: &[],
};

pub(crate) const BRANCHING_METHODS: [(&[u8], Call); 2] =
    [(b"hasChildren", has_children), (b"getChildren", get_children)];

pub(crate) static LIMITED_CLASS: BuiltIn =
    BuiltIn { name: b"LimitIterator", table: &LIMITED, make: construct_limited, methods: &METHODS, statics: &[] };

pub(crate) static INFINITE_CLASS: BuiltIn =
    BuiltIn { name: b"InfiniteIterator", table: &INFINITE, make: construct_infinite, methods: &METHODS, statics: &[] };

pub(crate) static UNREWOUND_CLASS: BuiltIn = BuiltIn {
    name: b"NoRewindIterator",
    table: &UNREWOUND,
    make: construct_unrewound,
    methods: &METHODS,
    statics: &[],
};

pub(crate) static EMPTY_CLASS: BuiltIn = BuiltIn {
    name: b"EmptyIterator",
    table: &EMPTY,
    make: construct_empty,
    methods: &[(b"rewind", nothing), (b"next", nothing), (b"valid", never), (b"current", no_value), (b"key", no_key)],
    statics: &[],
};

/// Throws the exception, and gives the null the call then has.
fn thrown(class: &[u8], message: &str) -> Mixed {
    assert!(names::raise(class, message), "{message}");

    Mixed::Null
}

/// The object a call makes over what it passes first, which is PHP's `Traversable`.
fn made(table: &'static Table, kind: Kind, arguments: *const Words, count: usize) -> Words {
    let name = match kind {
        Kind::Each => "IteratorIterator",
        Kind::Filtered => "CallbackFilterIterator",
        Kind::Branching => "RecursiveCallbackFilterIterator",
        Kind::Limited => "LimitIterator",
        Kind::Infinite => "InfiniteIterator",
        Kind::Unrewound => "NoRewindIterator",
    };
    // SAFETY: a call by name passes its arguments so.
    let mut given = taken(unsafe { passed(arguments, count) }).into_iter();
    let mut inner = given.next().unwrap_or(Mixed::Null);
    if !names::is_a(&inner, b"Traversable") {
        let held = names::type_name(&inner);
        let message =
            format!("{name}::__construct(): Argument #1 ($iterator) must be of type Traversable, {held} given");
        thrown(b"typeerror", &message);

        return Words::default();
    }
    if names::is_a(&inner, b"IteratorAggregate") {
        let class = names::class_of(&inner, b"");
        inner = names::invoke_method(b"getIterator", vec![inner.clone()], &class);
    }
    let (mut offset, mut limit, mut accept) = (0, -1, Mixed::Null);
    match kind {
        Kind::Filtered | Kind::Branching => accept = given.next().unwrap_or(Mixed::Null),
        Kind::Limited => {
            let int = |value: Option<Mixed>, or: i64| match value {
                Some(Mixed::Int(value)) => value,
                _ => or,
            };
            (offset, limit) = (int(given.next(), 0), int(given.next(), -1));
            let refused = if offset < 0 {
                Some("Argument #2 ($offset) must be greater than or equal to 0")
            } else if limit < -1 {
                Some("Argument #3 ($limit) must be greater than or equal to -1")
            } else {
                None
            };
            if let Some(refused) = refused {
                thrown(b"valueerror", &format!("LimitIterator::__construct(): {refused}"));

                return Words::default();
            }
        }
        Kind::Each | Kind::Infinite | Kind::Unrewound => {}
    }
    let held = Held { kind, inner, entry: RefCell::new(None), position: Cell::new(0), offset, limit, accept };

    Words::new(Mixed::Object(Reference::built_in(table, held)))
}

fn held_of(object: &Reference) -> Option<&Held> {
    [&EACH, &FILTERED, &BRANCHING, &LIMITED, &INFINITE, &UNREWOUND]
        .into_iter()
        .find_map(|table| object.held_by::<Held>(table))
}

/// Calls `answer` with what the object holds.
fn method(arguments: *const Words, count: usize, answer: impl FnOnce(&Held) -> Mixed) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let Some(Mixed::Object(object)) = values.first() else {
        panic!("a method of an iterator runs on its object");
    };
    let Some(held) = held_of(object) else {
        panic!("a method of an iterator runs on its object");
    };

    Words::new(answer(held))
}

unsafe extern "C" fn construct_each(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    made(&EACH, Kind::Each, arguments, count)
}

unsafe extern "C" fn construct_filtered(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    made(&FILTERED, Kind::Filtered, arguments, count)
}

unsafe extern "C" fn construct_branching(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    made(&BRANCHING, Kind::Branching, arguments, count)
}

unsafe extern "C" fn has_children(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held| held.ask(b"hasChildren").unwrap_or(Mixed::Null))
}

unsafe extern "C" fn get_children(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held| {
        let Some(children) = held.ask(b"getChildren") else {
            return Mixed::Null;
        };
        let held = Held {
            kind: Kind::Branching,
            inner: children,
            entry: RefCell::new(None),
            position: Cell::new(0),
            offset: 0,
            limit: -1,
            accept: held.accept.clone(),
        };

        Mixed::Object(Reference::built_in(&BRANCHING, held))
    })
}

unsafe extern "C" fn construct_limited(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    made(&LIMITED, Kind::Limited, arguments, count)
}

unsafe extern "C" fn construct_infinite(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    made(&INFINITE, Kind::Infinite, arguments, count)
}

unsafe extern "C" fn construct_unrewound(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    made(&UNREWOUND, Kind::Unrewound, arguments, count)
}

unsafe extern "C" fn rewind(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held| {
        if held.kind != Kind::Unrewound {
            held.rewind();
        }

        Mixed::Null
    })
}

unsafe extern "C" fn next(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held| {
        if held.kind == Kind::Unrewound {
            let _ = held.ask(b"next");
        } else {
            held.next();
        }

        Mixed::Null
    })
}

unsafe extern "C" fn valid(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held| {
        Mixed::Bool(match held.kind {
            Kind::Unrewound => held.valid(),
            _ => held.entry.borrow().is_some(),
        })
    })
}

unsafe extern "C" fn current(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held| match held.kind {
        Kind::Unrewound => held.ask(b"current").unwrap_or(Mixed::Null),
        _ => held.entry.borrow().as_ref().map_or(Mixed::Null, |entry| entry.1.clone()),
    })
}

unsafe extern "C" fn key(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held| match held.kind {
        Kind::Unrewound => held.ask(b"key").unwrap_or(Mixed::Null),
        _ => held.entry.borrow().as_ref().map_or(Mixed::Null, |entry| entry.0.clone()),
    })
}

unsafe extern "C" fn get_inner_iterator(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held| held.inner.clone())
}

unsafe extern "C" fn get_position(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held| Mixed::Int(held.position.get()))
}

/// A method the iterator does not have runs on the inner one, as PHP's forwards it.
unsafe extern "C" fn forwarded(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let mut values = taken(unsafe { passed(arguments, count) }).into_iter();
    let Some(Mixed::Object(object)) = values.next() else {
        panic!("a method of an iterator runs on its object");
    };
    let Some(held) = held_of(&object) else {
        panic!("a method of an iterator runs on its object");
    };

    Words::new(super::recursive_iterator::forward(&held.inner, values.collect()))
}

unsafe extern "C" fn construct_empty(_: *const c_void, _: *const Words, _: usize) -> Words {
    Words::new(Mixed::Object(Reference::built_in(&EMPTY, ())))
}

/// Drops what a method of `EmptyIterator` was passed, its object.
fn dropped(arguments: *const Words, count: usize) {
    // SAFETY: a method's call passes its arguments so.
    drop(taken(unsafe { passed(arguments, count) }));
}

unsafe extern "C" fn nothing(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    dropped(arguments, count);

    Words::new(Mixed::Null)
}

unsafe extern "C" fn never(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    dropped(arguments, count);

    Words::new(Mixed::Bool(false))
}

unsafe extern "C" fn no_value(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    dropped(arguments, count);

    Words::new(thrown(b"badmethodcallexception", "Accessing the value of an EmptyIterator"))
}

unsafe extern "C" fn no_key(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    dropped(arguments, count);

    Words::new(thrown(b"badmethodcallexception", "Accessing the key of an EmptyIterator"))
}
