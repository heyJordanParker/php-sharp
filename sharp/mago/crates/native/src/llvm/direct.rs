//! Which function a call through an object's table runs, where the program leaves one choice.
//!
//! A `map` is compiled for each place that calls it, so the function value it takes is of one lambda. The call of that
//! lambda then names it, and LLVM can write the lambda's body into the loop. So can it for a method of an interface that
//! only one class implements. A field keeps a function value too, such as the comparison of a queue, so what each holds
//! is followed as what a local holds is.

use std::collections::hash_map::Entry;

use mago_hash::HashMap;

use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Node;
use crate::walk::each_in;

use super::borrow::changed_by;

/// The slot of a function value's one function, which the runtime makes values of, too.
const FUNCTION: usize = 0;

/// What a local that holds a function value has held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    /// The values of one lambda.
    One(ClassId),
    Many,
}

/// The one choice of each call that has one.
pub(super) struct Direct {
    /// The function of each slot that holds the same one in every class that has it.
    slots: HashMap<usize, FunctionId>,
    /// The locals of each function that only hold the values of one lambda.
    locals: HashMap<(usize, usize), Held>,
    /// The fields of each class that do, or none where unknown code can write one.
    fields: Option<HashMap<(usize, usize), Held>>,
    /// The classes above and below each, which share its fields.
    kin: Vec<Vec<usize>>,
}

impl Direct {
    pub(super) fn of(program: &Program) -> Self {
        let mut slots: HashMap<usize, Option<FunctionId>> = HashMap::default();
        for class in &program.classes {
            for (slot, method) in class.methods.iter().enumerate().filter(|(slot, _)| *slot != FUNCTION) {
                if let Some(method) = method {
                    let one = slots.entry(slot).or_insert(Some(*method));
                    if *one != Some(*method) {
                        *one = None;
                    }
                }
            }
        }
        let mut found = Self {
            slots: slots.into_iter().filter_map(|(slot, method)| Some((slot, method?))).collect(),
            locals: HashMap::default(),
            fields: is_known(program).then(HashMap::default),
            kin: kin(program, &|kind| matches!(kind, Type::Function(_))),
        };
        // Code outside the program's own calls gives these functions what they take.
        let named = program.classes.iter().flat_map(|class| {
            let others = class.inherited.iter().map(|(_, function)| *function);
            let keyed = class.keyed.into_iter().flat_map(<[FunctionId; 2]>::from);

            class.methods.iter().flatten().copied().chain(others).chain(keyed).chain(class.writes)
        });
        let worker = program.worker.as_ref().map(|worker| [worker.start, worker.stop]);
        for function in named.chain(worker.into_iter().flatten()).chain([program.main]) {
            found.take_any(program, function);
        }
        while found.look(program) {}

        found
    }

    fn take_any(&mut self, program: &Program, function: FunctionId) {
        for parameter in 0..program.functions[function.0].parameters {
            self.locals.insert((function.0, parameter), Held::Many);
        }
    }

    /// Goes through every write of a local that holds a function value, and says whether one was of another lambda than
    /// those before it.
    fn look(&mut self, program: &Program) -> bool {
        let mut changed = false;
        for (id, function) in program.functions.iter().enumerate() {
            each_in(&function.body, &mut |node| {
                let mut give = |class: usize, index: usize, value: &Expression| {
                    if !matches!(program.classes[class].fields.get(index), Some(Type::Function(_))) {
                        return;
                    }
                    let held = self.held(id, value);
                    let (Some(held), Some(fields)) = (held, &mut self.fields) else {
                        return;
                    };
                    for kin in &self.kin[class] {
                        changed |= join(fields.entry((*kin, index)), held);
                    }
                };
                match node {
                    Node::Expression(Expression::SetField(_, class, index, value)) => give(class.0, *index, value),
                    Node::Expression(Expression::Initialize(_, class, values)) => {
                        for (index, value) in values {
                            give(class.0, *index, value);
                        }
                    }
                    _ => {}
                }
                let mut write = |to: usize, local: usize, value: Option<&Expression>| {
                    if !matches!(program.functions[to].locals.get(local), Some(Type::Function(_))) {
                        return;
                    }
                    let held = value.map_or(Some(Held::Many), |value| self.held(id, value));
                    let Some(held) = held else {
                        return;
                    };
                    changed |= join(self.locals.entry((to, local)), held);
                };
                match node {
                    Node::Statement(Statement::Set(local, value)) => write(id, local.0, Some(value)),
                    Node::Expression(Expression::Assign(local, value) | Expression::Replace(local, value)) => {
                        write(id, local.0, Some(value));
                    }
                    Node::Expression(Expression::Call(to, arguments)) => {
                        for (local, value) in arguments.iter().enumerate() {
                            write(to.0, local, Some(value));
                        }
                    }
                    Node::Expression(Expression::New(_, to, arguments) | Expression::Value(_, to, arguments)) => {
                        for (local, value) in arguments.iter().enumerate() {
                            write(to.0, local + 1, Some(value));
                        }
                    }
                    Node::Expression(Expression::Sorted(to, _, _, by) | Expression::Ranked(to, _, _, by)) => {
                        write(to.0, 0, Some(by))
                    }
                    Node::Expression(Expression::Parallel(to, ..)) => {
                        for local in 0..program.functions[to.0].parameters {
                            write(to.0, local, None);
                        }
                    }
                    _ => changed_by(node, &mut |local| write(id, local.0, None)),
                }
            });
        }

        changed
    }

    /// What the value is of, or none for one whose local nothing was found to write yet.
    fn held(&self, function: usize, value: &Expression) -> Option<Held> {
        match value {
            Expression::Allocate(class) | Expression::New(class, ..) => Some(Held::One(*class)),
            Expression::Initialize(object, ..) => self.held(function, object),
            Expression::At(_, value) | Expression::Then(_, value) => self.held(function, value),
            Expression::Local(Local(local)) => self.locals.get(&(function, *local)).copied(),
            Expression::Field(_, class, index) if let Some(fields) = &self.fields => {
                fields.get(&(class.0, *index)).copied()
            }
            // Nothing calls null.
            Expression::Null(_) => None,
            Expression::Conditional(_, one, other) => match (self.held(function, one), self.held(function, other)) {
                (Some(one), Some(other)) if one != other => Some(Held::Many),
                (one, other) => one.or(other),
            },
            _ => Some(Held::Many),
        }
    }

    /// The function that a call through the slot of `object` runs, where there is one, in the function `caller`.
    pub(super) fn called(
        &self,
        program: &[crate::mir::Class],
        caller: usize,
        slot: usize,
        object: Option<&Expression>,
    ) -> Option<FunctionId> {
        if slot != FUNCTION {
            return self.slots.get(&slot).copied();
        }
        match self.held(caller, object?) {
            Some(Held::One(class)) => program[class.0].methods.first().copied().flatten(),
            _ => None,
        }
    }
}

/// Adds what is given to what was held, and says whether that is another now.
fn join(place: Entry<'_, (usize, usize), Held>, held: Held) -> bool {
    match place {
        Entry::Vacant(place) => {
            place.insert(held);

            true
        }
        Entry::Occupied(mut place) => {
            let before = *place.get();
            if before != held {
                place.insert(Held::Many);
            }

            *place.get() != before
        }
    }
}

/// Whether the program's own code is all that writes the fields of its objects.
pub(super) fn is_known(program: &Program) -> bool {
    let mut known = !program.classes.iter().any(|class| class.numbered);
    for function in &program.functions {
        each_in(&function.body, &mut |node| {
            known &= !matches!(node, Node::Expression(Expression::Named(..) | Expression::Called(..)))
                && !matches!(node, Node::Expression(Expression::Runtime(symbol, ..) | Expression::Given(symbol, ..))
                    if ["sharp_new", "sharp_call", "sharp_property"].iter().any(|start| symbol.starts_with(start)));
        });
    }

    known
}

/// The classes above and below each that has a field `of` a type, itself among them.
pub(super) fn kin(program: &Program, of: &dyn Fn(Type) -> bool) -> Vec<Vec<usize>> {
    let related = |one: &Class, other: &Class| {
        one.name == other.name || one.above.contains(&other.name) || other.above.contains(&one.name)
    };
    let holds = |class: &Class| class.fields.iter().any(|kind| of(*kind));

    program
        .classes
        .iter()
        .map(|class| {
            let all = program.classes.iter().enumerate();

            if holds(class) {
                all.filter(|(_, other)| related(class, other)).map(|(at, _)| at).collect()
            } else {
                vec![]
            }
        })
        .collect()
}
