//! Gives a function that is passed a function value a copy that knows it, as Rust gives each closure one.
//!
//! A call through an object's table runs a function nobody knows before it runs. Where a function passes a lambda it
//! wrote itself, that function is known, so the code that takes it is written again for it, and calls it by its number.
//! LLVM then puts the lambda in the loop that runs it.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::VecDeque;

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::each_written;
use super::borrow::without_site;
use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::walk;
use crate::walk::Change;

/// The locals of a function whose object is of one class for as long as it runs, and the class.
type Known = BTreeMap<usize, ClassId>;

/// The program with the copies after its own functions.
pub(super) fn with_copies(program: &Program) -> Program {
    let mut program = program.clone();
    let mut copies = Copies {
        calls: calling(&program.functions),
        waits: program.functions.iter().map(|held| held.asynchronous || held.yields.is_some()).collect(),
        written: BTreeMap::new(),
        next: program.functions.len(),
        waiting: VecDeque::new(),
    };
    for function in &mut program.functions {
        copies.rewrite(function, Known::new(), &program.classes);
    }
    // A copy is written from the function as the program holds it by then, whose own lambdas are known.
    while let Some((of, passed)) = copies.waiting.pop_front() {
        let mut copy = program.functions[of.0].clone();
        copies.rewrite(&mut copy, passed, &program.classes);
        program.functions.push(copy);
    }

    program
}

struct Copies {
    /// The parameters that each function calls, or passes to a function that does.
    calls: BTreeSet<(usize, usize)>,
    /// Whether a call of each function gives an `Async` of it.
    waits: Vec<bool>,
    written: BTreeMap<(usize, Known), FunctionId>,
    /// The number the next copy has.
    next: usize,
    waiting: VecDeque<(FunctionId, Known)>,
}

impl Copies {
    fn rewrite(&mut self, function: &mut Function, passed: Known, classes: &[Class]) {
        let known = known(function, passed);
        let mut calls = Calls { copies: self, known, classes };
        walk::statements(&mut function.body, &mut calls);
    }

    /// The copy of the function that knows what it is passed.
    fn of(&mut self, function: FunctionId, passed: Known) -> FunctionId {
        *self.written.entry((function.0, passed)).or_insert_with_key(|(_, passed)| {
            self.waiting.push_back((function, passed.clone()));
            self.next += 1;

            FunctionId(self.next - 1)
        })
    }
}

/// A walk over one function, which has its calls run what they are known to.
struct Calls<'program> {
    copies: &'program mut Copies,
    known: Known,
    classes: &'program [Class],
}

impl Change for Calls<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        match found {
            Expression::Invoke(slot, _, values) => {
                let class = values.first().and_then(|object| class_of(object, &self.known));
                let runs = class.and_then(|class| *self.classes.get(class.0)?.methods.get(*slot)?);
                if let Some(runs) = runs.filter(|runs| !self.copies.waits[runs.0]) {
                    let mut values = std::mem::take(values);
                    for value in &mut values {
                        walk::expression(value, self);
                    }
                    *found = Expression::Call(runs, values);

                    return true;
                }
            }
            Expression::Call(function, values) => {
                let passed: Known = values
                    .iter()
                    .enumerate()
                    .filter(|(at, _)| self.copies.calls.contains(&(function.0, *at)))
                    .filter_map(|(at, value)| Some((at, class_of(value, &self.known)?)))
                    .collect();
                if !passed.is_empty() {
                    *function = self.copies.of(*function, passed);
                }
            }
            _ => {}
        }

        false
    }
}

/// The class of the object the expression gives, when it makes the object or reads a local that is known.
fn class_of(expression: &Expression, known: &Known) -> Option<ClassId> {
    match without_site(expression) {
        Expression::Local(local) => known.get(&local.0).copied(),
        Expression::Initialize(object, ..) => class_of(object, known),
        Expression::Allocate(class) | Expression::New(class, ..) => Some(*class),
        _ => None,
    }
}

/// What the function knows of its locals: those of `passed` it never writes, and each it writes once, with an object it
/// makes or one it knows.
fn known(function: &Function, mut passed: Known) -> Known {
    let mut writes = vec![0usize; function.locals.len()];
    let mut given: Vec<(Local, &Expression)> = Vec::new();
    each_in(&function.body, &mut |node| {
        each_written(node, &mut |local| writes[local.0] += 1);
        match node {
            Node::Statement(Statement::Set(local, value)) => given.push((*local, value)),
            Node::Expression(Expression::Assign(local, value)) => given.push((*local, value.as_ref())),
            _ => {}
        }
    });
    passed.retain(|local, _| writes[*local] == 0);
    for (local, value) in given {
        if local.0 >= function.parameters
            && writes[local.0] == 1
            && let Some(class) = class_of(value, &passed)
        {
            passed.insert(local.0, class);
        }
    }

    passed
}

/// The parameters whose function each function calls, or passes on to one that does.
fn calling(functions: &[Function]) -> BTreeSet<(usize, usize)> {
    let mut calls = BTreeSet::new();
    let mut passes: BTreeMap<(usize, usize), Vec<(usize, usize)>> = BTreeMap::new();
    for (at, function) in functions.iter().enumerate() {
        let parameter = |value: &Expression| match without_site(value) {
            Expression::Local(local) if local.0 < function.parameters => Some(local.0),
            _ => None,
        };
        each_in(&function.body, &mut |node| match node {
            Node::Expression(Expression::Invoke(_, _, values)) => {
                calls.extend(values.first().and_then(parameter).map(|held| (at, held)));
            }
            Node::Expression(Expression::Call(called, values)) => {
                for (to, value) in values.iter().enumerate() {
                    if let Some(held) = parameter(value) {
                        passes.entry((called.0, to)).or_default().push((at, held));
                    }
                }
            }
            _ => {}
        });
    }
    let mut waiting: Vec<(usize, usize)> = calls.iter().copied().collect();
    while let Some(called) = waiting.pop() {
        for &from in passes.get(&called).into_iter().flatten() {
            if calls.insert(from) {
                waiting.push(from);
            }
        }
    }

    calls
}

/// The functions that each slot runs on an object the program makes.
pub(super) fn run_by_slot(program: &Program) -> Vec<BTreeSet<usize>> {
    let mut made = vec![false; program.classes.len()];
    for function in &program.functions {
        each_in(&function.body, &mut |node| {
            if let Node::Expression(
                Expression::Allocate(class) | Expression::New(class, ..) | Expression::Case(class, _),
            ) = node
            {
                made[class.0] = true;
            }
        });
    }
    let mut runs: Vec<BTreeSet<usize>> = Vec::new();
    for (class, _) in program.classes.iter().zip(made).filter(|(_, made)| *made) {
        runs.resize_with(runs.len().max(class.methods.len()), BTreeSet::new);
        for (slot, method) in class.methods.iter().enumerate() {
            runs[slot].extend(method.map(|method| method.0));
        }
    }

    runs
}
