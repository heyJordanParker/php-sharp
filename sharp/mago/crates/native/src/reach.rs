//! Finds how a program gets to what the place it runs in doesn't have: the server to a package from npm, and the browser
//! to what only the server has.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::VecDeque;

use crate::mir::Class;
use crate::mir::Expression;
use crate::mir::Owners;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::walk;
use crate::mir::walk::Node;

/// The function of the library that asks the browser for a package, as every call of one does.
const ASKS: (&[u8], &[u8]) = (b"sharp\\browser\\dom", b"Dom::ask");

/// The function of the library that stands in the browser for a method of the server's that no route maps.
const UNMAPPED: (&[u8], &[u8]) = (b"sharp\\browser\\remote", b"Remote::unmapped");

/// What a program can't get to.
pub enum Lacks<'program> {
    /// A package from npm, for a server. The browser alone draws the classes of `pages`.
    Packages { pages: &'program BTreeSet<Vec<u8>> },
    /// A method no route maps, for a browser.
    Unmapped,
    /// These functions of the runtime.
    Functions(&'program BTreeSet<&'static str>),
}

/// The functions of the runtime that the program names.
pub fn runtime_functions(program: &mut Program) -> BTreeSet<&'static str> {
    let mut runs = Runs::default();
    for function in &mut program.functions {
        runs.block(&mut function.body);
    }

    runs.symbols
}

/// What a function may run.
#[derive(Default)]
struct Runs {
    /// The functions of the runtime.
    symbols: BTreeSet<&'static str>,
    functions: BTreeSet<usize>,
    /// The slots of interface methods, and of function values, that it calls.
    slots: BTreeSet<usize>,
    /// The classes whose objects it makes.
    classes: BTreeSet<usize>,
}

/// The functions from one the program starts with to one it lacks, or that calls what it lacks. Each calls the next.
pub fn way(program: &mut Program, owners: &Owners, lacks: &Lacks<'_>) -> Option<Vec<usize>> {
    let (none, symbols) = (BTreeSet::new(), BTreeSet::new());
    let (pages, symbols, named) = match lacks {
        Lacks::Packages { pages } => (*pages, &symbols, Some(ASKS)),
        Lacks::Unmapped => (&none, &symbols, Some(UNMAPPED)),
        Lacks::Functions(symbols) => (&none, *symbols, None),
    };
    let ends = named.and_then(|(class, name)| {
        owners.iter().find(|(at, owner)| *owner == class && program.functions[**at].name == name).map(|(at, _)| *at)
    });
    if ends.is_none() && symbols.is_empty() {
        return None;
    }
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
        if ends == Some(function) || !runs[function].symbols.is_disjoint(symbols) {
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
                    Expression::Runtime(symbol, ..) => {
                        self.symbols.insert(symbol);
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
