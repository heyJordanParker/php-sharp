//! Calls the lambda a function value always is by its function.
//!
//! `new Heap<Job>((Job one, Job other) => …)` keeps its order in a field, and each step of the heap calls it through the
//! field. Where every write the program has of the field gives it one lambda, the call goes to that lambda's function,
//! which LLVM then writes into the step, as Rust does for a closure in a generic struct. The same holds of a parameter
//! and a local. What each can hold is followed through the whole program with no order (Andersen 1994).

use mago_hash::HashMap;
use mago_hash::HashSet;

use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each_in;
use crate::walk::parts;

/// The slot of a function value's one function.
const FUNCTION: usize = 0;

/// Where a function value stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Slot {
    Local(usize, Local),
    Field(ClassId, usize),
}

/// The lambdas a slot can hold: those of one class, or any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    One(ClassId),
    Any,
}

struct Slots {
    classes: Vec<Class>,
    functions: Vec<Function>,
    /// Whether other classes share the fields of each class, so one of them may write its fields.
    shares: Vec<bool>,
    held: HashMap<Slot, Held>,
    changed: bool,
}

/// Has each call of a value that is always one lambda call the lambda's function, in a program that finds no field and no
/// method by its name.
pub(crate) fn call(program: &mut Program) {
    let (shares, outside) = (shares(program), outside(program));
    let mut slots = Slots {
        shares,
        classes: std::mem::take(&mut program.classes),
        functions: std::mem::take(&mut program.functions),
        held: HashMap::default(),
        changed: true,
    };
    for function in outside {
        slots.any_from(FunctionId(function), 0);
    }
    while std::mem::take(&mut slots.changed) {
        for at in 0..slots.functions.len() {
            let body = std::mem::take(&mut slots.functions[at].body);
            each_in(&body, &mut |node| slots.node(node, at));
            slots.functions[at].body = body;
        }
    }
    for at in 0..slots.functions.len() {
        let mut body = std::mem::take(&mut slots.functions[at].body);
        for statement in &mut body {
            slots.direct(Child::Statement(statement), at);
        }
        slots.functions[at].body = body;
    }
    program.classes = slots.classes;
    program.functions = slots.functions;
}

/// Whether a class extends each class or is extended by it.
fn shares(program: &Program) -> Vec<bool> {
    let bases: HashSet<&[u8]> = program.facts.iter().filter_map(|facts| facts.base.as_deref()).collect();
    let alone: HashSet<&[u8]> =
        program.facts.iter().filter(|facts| facts.base.is_none()).map(|facts| facts.value.as_slice()).collect();

    program
        .classes
        .iter()
        .map(|class| {
            let related = class.value.as_deref().is_some_and(|value| bases.contains(value) || !alone.contains(value));

            related || !class.parent.is_empty() || class.exception.is_some()
        })
        .collect()
}

/// The functions that code other than the program's calls gives their arguments.
fn outside(program: &Program) -> HashSet<usize> {
    let mut found: HashSet<usize> = HashSet::default();
    found.insert(program.main.0);
    if let Some(worker) = &program.worker {
        found.extend([worker.start.0, worker.stop.0]);
    }
    for class in &program.classes {
        found.extend(class.methods.iter().flatten().map(|function| function.0));
        found.extend(class.writes.iter().map(|function| function.0));
        found.extend(class.keyed.iter().flat_map(|(equals, hash)| [equals.0, hash.0]));
        found.extend(class.inherited.iter().map(|(_, function)| function.0));
        found.extend(class.restricted.iter().map(|(function, _)| function.0));
        found.extend(class.signatures.iter().map(|(function, _)| function.0));
        found.extend(class.properties.iter().flat_map(|held| held.word.iter().chain(&held.set)).map(|held| held.0));
    }

    found
}

impl Slots {
    /// Has each parameter of the function from the one on hold any lambda.
    fn any_from(&mut self, function: FunctionId, first: usize) {
        for local in first..self.functions[function.0].parameters {
            self.write(Slot::Local(function.0, Local(local)), Some(Held::Any));
        }
    }

    fn node(&mut self, node: Node<'_>, of: usize) {
        match node {
            Node::Statement(Statement::Set(local, value)) => self.set(*local, value, of),
            Node::Statement(Statement::ForEach { key, value, .. }) => {
                for local in key.iter().chain([value]) {
                    self.write(Slot::Local(of, *local), Some(Held::Any));
                }
            }
            Node::Expression(expression) => match expression {
                Expression::Assign(local, value) | Expression::Replace(local, value) => self.set(*local, value, of),
                Expression::Address(local) => self.write(Slot::Local(of, *local), Some(Held::Any)),
                Expression::Parsed(_, _, one, other) => {
                    for local in [one, other] {
                        self.write(Slot::Local(of, *local), Some(Held::Any));
                    }
                }
                Expression::SetField(_, class, field, value) => self.set_field(*class, *field, value, of),
                Expression::Initialize(_, class, values) => {
                    for (field, value) in values {
                        self.set_field(*class, *field, value, of);
                    }
                }
                Expression::Call(function, arguments) => self.arguments(*function, arguments, 0, of),
                Expression::New(_, constructor, arguments) | Expression::Value(_, constructor, arguments) => {
                    self.arguments(*constructor, arguments, 1, of);
                }
                Expression::Parallel(function, ..) => self.any_from(*function, 0),
                Expression::Sorted(function, _, _, by) | Expression::Ranked(function, _, _, by) => {
                    self.any_from(*function, 1);
                    self.arguments(*function, std::slice::from_ref(&**by), 0, of);
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn arguments(&mut self, function: FunctionId, arguments: &[Expression], first: usize, of: usize) {
        for (at, argument) in arguments.iter().enumerate() {
            let slot = Slot::Local(function.0, Local(first + at));
            if self.holds_function(slot) {
                let held = self.value(argument, of);
                self.write(slot, held);
            }
        }
    }

    fn set(&mut self, local: Local, value: &Expression, of: usize) {
        let slot = Slot::Local(of, local);
        if self.holds_function(slot) {
            let held = self.value(value, of);
            self.write(slot, held);
        }
    }

    fn set_field(&mut self, class: ClassId, field: usize, value: &Expression, of: usize) {
        let slot = Slot::Field(class, field);
        if self.holds_function(slot) {
            let held = self.value(value, of);
            self.write(slot, held);
        }
    }

    fn holds_function(&self, slot: Slot) -> bool {
        let kind = match slot {
            Slot::Local(function, local) => self.functions[function].locals.get(local.0),
            Slot::Field(class, field) => self.classes[class.0].fields.get(field),
        };

        matches!(kind, Some(Type::Function(_)))
    }

    fn write(&mut self, slot: Slot, held: Option<Held>) {
        let Some(held) = held else {
            return;
        };
        let before = self.held.get(&slot).copied();
        let after = joined(before, Some(held));
        if after != before {
            self.held.insert(slot, after.unwrap_or(Held::Any));
            self.changed = true;
        }
    }

    /// What the value can be, or none while no write that reaches it was found.
    fn value(&self, value: &Expression, of: usize) -> Option<Held> {
        match value {
            Expression::At(_, value)
            | Expression::Initialize(value, ..)
            | Expression::Assign(_, value)
            | Expression::Then(_, value) => self.value(value, of),
            Expression::Allocate(class) if function_of(&self.classes[class.0]).is_some() => Some(Held::One(*class)),
            Expression::Conditional(_, one, other) => joined(self.value(one, of), self.value(other, of)),
            Expression::Local(local) => self.held.get(&Slot::Local(of, *local)).copied(),
            Expression::Field(_, class, field) if !self.shares[class.0] => {
                self.held.get(&Slot::Field(*class, *field)).copied()
            }
            // No code calls a value that may be null before it asked.
            Expression::Null(_) => None,
            _ => Some(Held::Any),
        }
    }

    /// The function the call of a value always runs.
    fn called(&self, invoke: &Expression, of: usize) -> Option<FunctionId> {
        let Expression::Invoke(FUNCTION, returns, values) = invoke else {
            return None;
        };
        let Some(Held::One(class)) = self.value(values.first()?, of) else {
            return None;
        };
        let function = function_of(&self.classes[class.0])?;
        let called = &self.functions[function.0];
        let is_same = called.returns == *returns && called.parameters == values.len();

        (is_same && !called.asynchronous && called.yields.is_none()).then_some(function)
    }

    fn direct(&self, child: Child<'_>, of: usize) {
        match child {
            Child::Expression(expression) => {
                children(expression, &mut |child| self.direct(child, of));
                let function = self.called(expression, of);
                if let (Expression::Invoke(_, _, values), Some(function)) = (&mut *expression, function) {
                    *expression = Expression::Call(function, std::mem::take(values));
                }
            }
            Child::Statement(statement) => parts(statement, &mut |child| self.direct(child, of)),
            Child::Statements(statements) => {
                for statement in statements {
                    self.direct(Child::Statement(statement), of);
                }
            }
            Child::Place(Place::Field(object, ..)) => self.direct(Child::Expression(object), of),
            Child::Place(Place::Element(outer, index)) => {
                self.direct(Child::Place(outer), of);
                self.direct(Child::Expression(index), of);
            }
            Child::Place(Place::Local(_)) => {}
        }
    }
}

fn joined(one: Option<Held>, other: Option<Held>) -> Option<Held> {
    match (one, other) {
        (Some(one), Some(other)) if one != other => Some(Held::Any),
        (one, other) => one.or(other),
    }
}

fn function_of(class: &Class) -> Option<FunctionId> {
    class.methods.get(FUNCTION).copied().flatten()
}
