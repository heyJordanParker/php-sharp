//! Finds where the server's program would call a package from npm, which only a browser runs.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::VecDeque;

use crate::mir::Class;
use crate::mir::Expression;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::walk;
use crate::mir::walk::Node;

/// The function of the library that asks the browser for a package, as every call of one does.
const ASKS: (&[u8], &[u8]) = (b"sharp\\browser\\dom", b"Dom::ask");

/// What a function may run.
#[derive(Default)]
struct Runs {
    functions: BTreeSet<usize>,
    /// The slots of interface methods, and of function values, that it calls.
    slots: BTreeSet<usize>,
    /// The classes whose objects it makes.
    classes: BTreeSet<usize>,
}

/// The class of each function that one declares, by the function's place in [`Program::functions`]. Each is in lowercase.
pub type Owners = BTreeMap<usize, Vec<u8>>;

/// The functions from one the program starts with to the one that asks the browser, each of which calls the next. None
/// where no such way exists, but through a class of `pages`, which the browser draws.
pub fn called(program: &mut Program, owners: &Owners, pages: &BTreeSet<Vec<u8>>) -> Option<Vec<usize>> {
    let (class, name) = ASKS;
    let asks = owners.iter().find(|(at, owner)| *owner == class && program.functions[**at].name == name);
    let asks = *asks?.0;
    let runs: Vec<Runs> = program
        .functions
        .iter_mut()
        .enumerate()
        .map(|(at, function)| {
            let mut runs = Runs::default();
            if !owners.get(&at).is_some_and(|class| pages.contains(class)) {
                runs.block(&mut function.body);
            }

            runs
        })
        .collect();

    let started = program.worker.iter().flat_map(|worker| [worker.start.0, worker.stop.0]);
    let mut waiting: VecDeque<usize> = started.chain([program.main.0]).collect();
    let mut callers: BTreeMap<usize, Option<usize>> = waiting.iter().map(|first| (*first, None)).collect();
    // A call of an interface's method runs that of each class whose objects the program has made.
    let (mut slots, mut made) = (BTreeMap::new(), BTreeMap::new());
    while let Some(function) = waiting.pop_front() {
        if function == asks {
            let mut way = vec![function];
            while let Some(Some(caller)) = callers.get(way.last()?) {
                way.push(*caller);
            }

            way.reverse();

            return Some(way);
        }
        let does = &runs[function];
        let mut next: Vec<(usize, usize)> = does.functions.iter().map(|called| (*called, function)).collect();
        let runs_of = |class: usize, slot: usize| program.classes[class].methods.get(slot).copied().flatten();
        for class in &does.classes {
            if made.insert(*class, function).is_none() {
                // The runtime calls a function value that it is handed, as the one that answers a request.
                if is_function(&program.classes[*class]) {
                    next.extend(program.classes[*class].methods.iter().flatten().map(|method| (method.0, function)));
                }
                next.extend(slots.iter().filter_map(|(slot, caller)| Some((runs_of(*class, *slot)?.0, *caller))));
            }
        }
        for slot in &does.slots {
            if slots.insert(*slot, function).is_none() {
                next.extend(made.keys().filter_map(|class| Some((runs_of(*class, *slot)?.0, function))));
            }
        }
        for (called, caller) in next {
            callers.entry(called).or_insert_with(|| {
                waiting.push_back(called);

                Some(caller)
            });
        }
    }

    None
}

fn is_function(class: &Class) -> bool {
    class.name.starts_with(b"lambda") || class.value.as_deref().is_some_and(|value| value.starts_with(b"Function<"))
}

impl Runs {
    fn block(&mut self, block: &mut Vec<Statement>) {
        for statement in block {
            self.node(Node::Statement(statement));
        }
    }

    fn node(&mut self, node: Node<'_>) {
        match node {
            Node::Statement(statement) => walk::of_statement(statement, &mut |part| self.node(part)),
            Node::Block(block) => self.block(block),
            Node::Place(place) => walk::of_place(place, &mut |part| self.node(part)),
            Node::Expression(expression) => {
                match expression {
                    Expression::New(class, constructor, _) => {
                        self.classes.insert(class.0);
                        self.functions.insert(constructor.0);
                    }
                    Expression::Allocate(class) | Expression::Case(class, _) | Expression::Copy(class, _) => {
                        self.classes.insert(class.0);
                    }
                    Expression::Call(function, _) | Expression::Parallel(function, ..) => {
                        self.functions.insert(function.0);
                    }
                    Expression::Invoke(slot, ..) => {
                        self.slots.insert(*slot);
                    }
                    _ => {}
                }
                walk::of_expression(expression, &mut |part| self.node(part));
            }
        }
    }
}
