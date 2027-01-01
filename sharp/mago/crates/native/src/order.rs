//! Numbers what the lowering of each file added in the order the program uses it, which is the same each time the
//! program is compiled, whichever thread came first.

use std::cell::Cell;
use std::cell::RefCell;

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

/// What is added, each once the program is found to use it, in the order it is found.
struct Found {
    /// How many classes and functions come before those added.
    first: [usize; 2],
    /// The number of each added class and function.
    numbers: [RefCell<Vec<Option<usize>>>; 2],
    /// The added classes and functions found, by their places among those added.
    order: [RefCell<Vec<usize>>; 2],
    /// The name each found class takes if it is a lambda's: the code that makes it, and which of its lambdas it is.
    names: RefCell<Vec<u64>>,
    /// What tells the code that is read from all other, and how many classes it was found to make.
    reader: Cell<(u64, u64)>,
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

        *number.get_or_insert_with(|| {
            let mut order = self.order[of].borrow_mut();
            order.push(place);
            if of == CLASS {
                let mut names = self.names.borrow_mut();
                // Two functions of one name in one file, as one method for two types, may each make a lambda.
                loop {
                    let (reader, before) = self.reader.get();
                    self.reader.set((reader, before + 1));
                    let name = text_hash(format!("{reader:x}.{before}").as_bytes());
                    if !names.contains(&name) {
                        names.push(name);
                        break;
                    }
                }
            }

            self.first[of] + order.len() - 1
        })
    }

    fn found(&self, of: usize, at: usize) -> Option<usize> {
        self.order[of].borrow().get(at).copied()
    }
}

const CLASS: usize = 0;
const FUNCTION: usize = 1;

impl Numbers for Found {
    fn class(&self, class: usize) -> usize {
        self.number(CLASS, class)
    }

    fn function(&self, function: usize) -> usize {
        self.number(FUNCTION, function)
    }
}

/// What tells the function from every other: its name and the file it stands in.
pub(crate) fn identity(function: &Function) -> u64 {
    let file = function.body.iter().find_map(|statement| match statement {
        Statement::Line(site) => Some(site.file.as_bytes()),
        _ => None,
    });

    text_hash(&[&function.name, b"\n".as_slice(), file.unwrap_or_default()].concat())
}

/// Appends each of `added` that `classes`, `functions`, `ends`, the functions that come after them all, and what plain
/// PHP is told of the program use.
pub(crate) fn add(
    classes: &mut Vec<Class>,
    functions: &mut Vec<Function>,
    ends: &mut [Function],
    (children, made): (&mut [PlainChild], &mut [PlainMade]),
    added: (Vec<Class>, Vec<Function>),
) {
    let found = Found {
        first: [classes.len(), functions.len()],
        numbers: [RefCell::new(vec![None; added.0.len()]), RefCell::new(vec![None; added.1.len()])],
        order: [RefCell::default(), RefCell::default()],
        names: RefCell::default(),
        reader: Cell::default(),
    };
    let offsets = Offsets::by(&found, classes.len() + added.0.len());
    for class in classes.iter_mut() {
        found.reader.set((text_hash(&class.name), 0));
        shift_class(class, offsets);
    }
    for function in functions.iter_mut().chain(ends) {
        found.reader.set((identity(function), 0));
        statements(&mut function.body, offsets);
    }
    let told = |(function, taken): &mut (FunctionId, Vec<Taken>)| {
        offsets.function(function);
        for taken in taken {
            shift_taken(taken, offsets);
        }
    };
    found.reader.set((0, 0));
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
    let (mut added_classes, mut added_functions) =
        (added.0.into_iter().map(Some).collect::<Vec<_>>(), added.1.into_iter().map(Some).collect::<Vec<_>>());
    let [mut class_at, mut function_at] = [0, 0];
    loop {
        if let Some(place) = found.found(CLASS, class_at) {
            let Some(mut class) = added_classes[place].take() else { break };
            let name = found.names.borrow()[class_at];
            if class.name.starts_with(LAMBDA.as_bytes()) {
                class.name = format!("{LAMBDA}{name:016x}").into_bytes();
                // The lambda's function is its class's `__invoke`.
                let invoked = class.methods.first().copied().flatten().and_then(|function| {
                    added_functions.get_mut(function.0.checked_sub(found.first[FUNCTION])?)?.as_mut()
                });
                if let Some(function) = invoked
                    && function.name.starts_with(LAMBDA.as_bytes())
                {
                    function.name = [class.name.as_slice(), b"::__invoke"].concat();
                }
            }
            found.reader.set((text_hash(&[class.name.as_slice(), &name.to_be_bytes()].concat()), 0));
            shift_class(&mut class, offsets);
            classes.push(class);
            class_at += 1;
        } else if let Some(place) = found.found(FUNCTION, function_at) {
            let Some(mut function) = added_functions[place].take() else { break };
            found.reader.set((identity(&function), 0));
            statements(&mut function.body, offsets);
            functions.push(function);
            function_at += 1;
        } else {
            break;
        }
    }
}
