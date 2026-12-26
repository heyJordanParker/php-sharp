//! ext/spl's `RecursiveIteratorIterator`, which walks a `RecursiveIterator` and the children it gives, as one walk. Its
//! steps are `spl_recursive_it_move_forward_ex`'s.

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

/// `SELF_FIRST` and `CHILD_FIRST`. Any other mode gives the leaves alone, as `LEAVES_ONLY` does.
const SELF_FIRST: i64 = 1;
const CHILD_FIRST: i64 = 2;

/// Where a level is between two entries.
#[derive(Clone, Copy)]
enum State {
    Start,
    Test,
    Parent,
    Child,
    Next,
}

struct Held {
    mode: i64,
    /// The iterator of each depth, the outer one first, with where it is.
    levels: RefCell<Vec<(Mixed, State)>>,
    max_depth: Cell<i64>,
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
    /// The depth of the walk, the iterator of that depth, and where it is.
    fn top(&self) -> (usize, Mixed, State) {
        let levels = self.levels.borrow();
        let depth = levels.len() - 1;

        (depth, levels[depth].0.clone(), levels[depth].1)
    }

    fn set(&self, state: State) {
        if let Some(level) = self.levels.borrow_mut().last_mut() {
            level.1 = state;
        }
    }

    /// Walks to the next entry the mode gives, or past the last one.
    fn forward(&self) -> Option<()> {
        loop {
            let (depth, iterator, state) = self.top();
            match state {
                State::Next => {
                    ask(&iterator, b"next")?;
                    self.set(State::Start);
                }
                State::Start => {
                    if ask(&iterator, b"valid")?.to_bool() {
                        self.set(State::Test);
                    } else if depth == 0 {
                        return Some(());
                    } else {
                        let ended = self.levels.borrow_mut().pop();
                        drop(ended);
                    }
                }
                State::Test => {
                    if ask(&iterator, b"hasChildren")?.to_bool() {
                        let max = self.max_depth.get();
                        if max == -1 || max > depth as i64 {
                            self.set(if self.mode == SELF_FIRST { State::Parent } else { State::Child });
                            continue;
                        }
                        if self.mode != SELF_FIRST && self.mode != CHILD_FIRST {
                            self.set(State::Next);
                            continue;
                        }
                    }
                    self.set(State::Next);

                    return Some(());
                }
                State::Parent => {
                    self.set(if self.mode == SELF_FIRST { State::Child } else { State::Next });

                    return Some(());
                }
                State::Child => {
                    let children = ask(&iterator, b"getChildren")?;
                    if !names::is_a(&children, b"RecursiveIterator") {
                        let message = "Objects returned by RecursiveIterator::getChildren() must implement \
                                       RecursiveIterator";
                        assert!(names::raise(b"unexpectedvalueexception", message), "{message}");

                        return None;
                    }
                    self.set(if self.mode == CHILD_FIRST { State::Parent } else { State::Next });
                    self.levels.borrow_mut().push((children.clone(), State::Start));
                    ask(&children, b"rewind")?;
                }
            }
        }
    }

    fn rewind(&self) {
        let ended = self.levels.borrow_mut().split_off(1);
        drop(ended);
        self.set(State::Start);
        let (_, outer, _) = self.top();
        if ask(&outer, b"rewind").is_some() {
            let _ = self.forward();
        }
    }
}

static TABLE: Table = Table::built_in::<Held>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: b"RecursiveIteratorIterator",
    table: &TABLE,
    make: construct,
    methods: &[
        (b"rewind", rewind),
        (b"valid", valid),
        (b"current", current),
        (b"key", key),
        (b"next", next),
        (b"getDepth", get_depth),
        (b"getInnerIterator", get_inner_iterator),
        (b"getSubIterator", get_sub_iterator),
        (b"setMaxDepth", set_max_depth),
        (b"getMaxDepth", get_max_depth),
        (b"__call", forwarded),
    ],
    statics: &[],
};

/// A method the walk does not have runs on the iterator of its depth, as PHP's forwards it.
unsafe extern "C" fn forwarded(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| forward(&held.top().1, values))
}

/// Calls on the iterator what `__call` takes: the method's name, and the arguments as an array.
pub(crate) fn forward(iterator: &Mixed, values: Vec<Mixed>) -> Mixed {
    let mut values = values.into_iter();
    let (Some(Mixed::String(name)), Some(Mixed::Array(given))) = (values.next(), values.next()) else {
        return Mixed::Null;
    };
    let arguments = std::iter::once(iterator.clone()).chain(given.iter().map(|entry| entry.1)).collect();

    names::invoke_method(&name, arguments, &names::class_of(iterator, b""))
}

/// Calls `answer` with what the object holds, and the values the call passes.
fn method(arguments: *const Words, count: usize, answer: impl FnOnce(&Held, Vec<Mixed>) -> Mixed) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let mut values = taken(unsafe { passed(arguments, count) }).into_iter();
    let Some(Mixed::Object(object)) = values.next() else {
        panic!("a method of RecursiveIteratorIterator runs on its object");
    };
    let Some(held) = object.held_by::<Held>(&TABLE) else {
        panic!("a method of RecursiveIteratorIterator runs on its object");
    };

    Words::new(answer(held, values.collect()))
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let mut given = taken(unsafe { passed(arguments, count) }).into_iter();
    let mut outer = given.next().unwrap_or(Mixed::Null);
    if names::is_a(&outer, b"IteratorAggregate") {
        let class = names::class_of(&outer, b"");
        outer = names::invoke_method(b"getIterator", vec![outer.clone()], &class);
    }
    if !names::is_a(&outer, b"RecursiveIterator") {
        let message = "An instance of RecursiveIterator or IteratorAggregate creating it is required";
        assert!(names::raise(b"invalidargumentexception", message), "{message}");

        return Words::default();
    }
    let mode = match given.next() {
        Some(Mixed::Int(mode)) => mode,
        _ => 0,
    };
    let held = Held { mode, levels: RefCell::new(vec![(outer, State::Start)]), max_depth: Cell::new(-1) };

    Words::new(Mixed::Object(Reference::built_in(&TABLE, held)))
}

unsafe extern "C" fn rewind(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        held.rewind();

        Mixed::Null
    })
}

unsafe extern "C" fn next(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        let _ = held.forward();

        Mixed::Null
    })
}

unsafe extern "C" fn valid(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        let levels: Vec<Mixed> = held.levels.borrow().iter().rev().map(|level| level.0.clone()).collect();

        Mixed::Bool(levels.iter().any(|level| ask(level, b"valid").is_some_and(|valid| valid.to_bool())))
    })
}

unsafe extern "C" fn current(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| ask(&held.top().1, b"current").unwrap_or(Mixed::Null))
}

unsafe extern "C" fn key(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| ask(&held.top().1, b"key").unwrap_or(Mixed::Null))
}

unsafe extern "C" fn get_depth(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Int(held.top().0 as i64))
}

unsafe extern "C" fn get_inner_iterator(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| held.top().1)
}

unsafe extern "C" fn get_sub_iterator(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        let levels = held.levels.borrow();
        let level = match values.first() {
            Some(Mixed::Int(level)) => usize::try_from(*level).ok(),
            _ => Some(levels.len() - 1),
        };

        level.and_then(|level| levels.get(level)).map_or(Mixed::Null, |level| level.0.clone())
    })
}

unsafe extern "C" fn set_max_depth(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        let depth = match values.first() {
            Some(Mixed::Int(depth)) => *depth,
            _ => -1,
        };
        if depth < -1 {
            let message = "RecursiveIteratorIterator::setMaxDepth(): Argument #1 ($maxDepth) must be greater than or \
                           equal to -1";
            assert!(names::raise(b"valueerror", message), "{message}");
        } else {
            held.max_depth.set(depth);
        }

        Mixed::Null
    })
}

unsafe extern "C" fn get_max_depth(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| match held.max_depth.get() {
        -1 => Mixed::Bool(false),
        depth => Mixed::Int(depth),
    })
}
