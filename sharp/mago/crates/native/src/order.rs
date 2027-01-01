//! Numbers what the lowering of each file added in the order the program uses it, which is the same each time the
//! program is compiled, whichever thread came first.

#![allow(clippy::big_endian_bytes, reason = "a hash takes the bytes of a number in any one order")]

use std::cell::Cell;
use std::cell::RefCell;

use mago_hash::HashMap;
use mago_hash::HashSet;

use crate::front::PlainChild;
use crate::front::PlainMade;
use crate::mir::Class;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Statement;
use crate::mir::Taken;
use crate::mir::text_hash;
use crate::package::Numbers;
use crate::package::Offsets;
use crate::package::shift_class;
use crate::package::shift_taken;
use crate::package::statements;

/// What a lambda's class is named before its number.
const LAMBDA: &str = "lambda@";

/// What stands before the number in the name of a function that lowering added.
const NUMBER: char = '$';

/// The name of a class or a function that lowering added without what tells it from others of the name.
pub(crate) fn kind(name: &[u8]) -> &[u8] {
    if name.starts_with(LAMBDA.as_bytes()) {
        return LAMBDA.as_bytes();
    }

    name.iter().rposition(|byte| char::from(*byte) == NUMBER).map_or(name, |at| &name[..at])
}

/// What is added, each once the program is found to use it, in the order it is found.
struct Found {
    /// How many classes and functions come before those added.
    first: [usize; 2],
    /// The number of each added class and function.
    numbers: [RefCell<Vec<Option<usize>>>; 2],
    /// The added classes and functions found, by their places among those added.
    order: [RefCell<Vec<usize>>; 2],
    /// What names each of those found, where its name has to tell it from others: the code that uses it first, and which
    /// of the ones that code uses it is.
    names: [RefCell<Vec<u64>>; 2],
    /// Those names, each once.
    taken: RefCell<HashSet<u64>>,
    /// What tells the code that is read from all other, and how many it was found to use first.
    reader: Cell<(u64, u64)>,
    /// The file whose code is read, and the file whose code alone uses each of those found.
    owner: Cell<Owner>,
    owners: [RefCell<Vec<Owner>>; 2],
}

/// The one file of the app whose code uses a function, as the hash of its name, or nothing for one that no file or
/// several use.
pub type Owner = Option<u64>;

/// The [`Owner`] that the file `name` is.
#[must_use]
pub fn owner(name: &[u8]) -> Owner {
    Some(text_hash(name))
}

impl Found {
    fn number(&self, of: usize, held: usize) -> usize {
        let Some(place) = held.checked_sub(self.first[of]) else {
            return held;
        };
        let mut numbers = self.numbers[of].borrow_mut();
        let Some(number) = numbers.get_mut(place) else {
            return held;
        };
        let owner = self.owner.get();
        if let Some(number) = number {
            let mut owners = self.owners[of].borrow_mut();
            if let Some(before) = owners.get_mut(*number - self.first[of])
                && *before != owner
            {
                *before = None;
            }
        }

        *number.get_or_insert_with(|| {
            let mut order = self.order[of].borrow_mut();
            order.push(place);
            self.owners[of].borrow_mut().push(owner);
            // Two functions of one name in one file, as one method for two types, may each make a lambda.
            loop {
                let (reader, before) = self.reader.get();
                self.reader.set((reader, before + 1));
                let name = text_hash(format!("{reader:x}.{before}").as_bytes());
                if self.taken.borrow_mut().insert(name) {
                    self.names[of].borrow_mut().push(name);
                    break;
                }
            }

            self.first[of] + order.len() - 1
        })
    }

    /// The one found at `at`, whose code is read next.
    fn found(&self, of: usize, at: usize) -> Option<usize> {
        let place = self.order[of].borrow().get(at).copied()?;
        self.owner.set(self.owners[of].borrow()[at]);

        Some(place)
    }
}

pub(crate) const CLASS: usize = 0;
pub(crate) const FUNCTION: usize = 1;

impl Numbers for Found {
    fn class(&self, class: usize) -> usize {
        self.number(CLASS, class)
    }

    fn function(&self, function: usize) -> usize {
        self.number(FUNCTION, function)
    }
}

/// What tells the function from every other: its name and the file it stands in, which its code says where no owner does.
pub(crate) fn identity(function: &Function, owner: Owner) -> u64 {
    if let Some(owner) = owner {
        return text_hash(&[&function.name, b"\n".as_slice(), &owner.to_be_bytes()].concat());
    }
    let file = function.body.iter().find_map(|statement| match statement {
        Statement::Line(site) => Some(site.file.as_bytes()),
        _ => None,
    });

    text_hash(&[&function.name, b"\n".as_slice(), file.unwrap_or_default()].concat())
}

/// Appends each of `added` that `classes`, `functions`, `ends`, the functions that come after them all, and what plain
/// PHP is told of the program use. `owners` says which file each of `functions` is of, and gets that of each function
/// appended. `first` is the number of the first class and of the first function of `added`. Gives the places of those
/// appended, in order.
pub(crate) fn add(
    first: [usize; 2],
    classes: &mut Vec<Class>,
    functions: &mut Vec<Function>,
    ends: &mut [Function],
    (children, made): (&mut [PlainChild], &mut [PlainMade]),
    added: (&[Class], &[Function]),
    owners: &mut Vec<Owner>,
) -> [Vec<usize>; 2] {
    let found = Found {
        first,
        numbers: [RefCell::new(vec![None; added.0.len()]), RefCell::new(vec![None; added.1.len()])],
        order: [RefCell::default(), RefCell::default()],
        names: [RefCell::default(), RefCell::default()],
        taken: RefCell::default(),
        reader: Cell::default(),
        owner: Cell::default(),
        owners: [RefCell::default(), RefCell::default()],
    };
    let offsets = Offsets::by(&found, first[CLASS] + added.0.len());
    for class in classes.iter_mut() {
        found.reader.set((text_hash(&class.name), 0));
        shift_class(class, offsets);
    }
    let of_files = owners.iter().copied().chain(std::iter::repeat(None));
    for (function, owner) in functions.iter_mut().chain(ends).zip(of_files) {
        found.owner.set(owner);
        found.reader.set((identity(function, owner), 0));
        statements(&mut function.body, offsets);
    }
    let told = |(function, taken): &mut (FunctionId, Vec<Taken>)| {
        offsets.function(function);
        for taken in taken {
            shift_taken(taken, offsets);
        }
    };
    found.reader.set((0, 0));
    found.owner.set(None);
    for child in children {
        child.construct.iter_mut().for_each(told);
        for (_, function) in &mut child.methods {
            offsets.function(function);
        }
        for (_, read, write) in &mut child.properties {
            offsets.function(read);
            offsets.function(write);
        }
    }
    for made in made {
        made.construct.iter_mut().chain(&mut made.methods).for_each(told);
    }
    let mut invoked: HashMap<usize, Vec<u8>> = HashMap::default();
    let [mut class_at, mut function_at] = [0, 0];
    loop {
        if let Some(place) = found.found(CLASS, class_at) {
            let mut class = added.0[place].clone();
            let name = found.names[CLASS].borrow()[class_at];
            if class.name.starts_with(LAMBDA.as_bytes()) {
                class.name = format!("{LAMBDA}{name:016x}").into_bytes();
                // The lambda's function is its class's `__invoke`.
                if let Some(function) = class.methods.first().copied().flatten()
                    && let Some(place) = function.0.checked_sub(first[FUNCTION])
                {
                    invoked.insert(place, [class.name.as_slice(), b"::__invoke"].concat());
                }
            }
            found.reader.set((text_hash(&[class.name.as_slice(), &name.to_be_bytes()].concat()), 0));
            shift_class(&mut class, offsets);
            classes.push(class);
            class_at += 1;
        } else if let Some(place) = found.found(FUNCTION, function_at) {
            let mut function = added.1[place].clone();
            if function.name.starts_with(LAMBDA.as_bytes())
                && let Some(name) = invoked.remove(&place)
            {
                function.name = name;
            }
            // Its own number is another each time the program is lowered.
            let number = format!("{NUMBER}{}", first[FUNCTION] + place);
            if let Some(named) = function.name.strip_suffix(number.as_bytes()) {
                let hash = found.names[FUNCTION].borrow()[function_at];
                function.name = [named, format!("{NUMBER}{hash:016x}").as_bytes()].concat();
            }
            found.reader.set((identity(&function, None), 0));
            statements(&mut function.body, offsets);
            functions.push(function);
            function_at += 1;
        } else {
            break;
        }
    }
    owners.extend(found.owners[FUNCTION].borrow().iter());

    found.order.map(RefCell::into_inner)
}
