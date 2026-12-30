//! Which function a call through an object's table runs, where the program leaves one choice.
//!
//! A `map` is compiled for each place that calls it, so the function value it takes is of one lambda. The call of that
//! lambda then names it, and LLVM can write the lambda's body into the loop. So can it for a method of an interface that
//! only one class implements.

use mago_hash::HashMap;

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
                let mut write = |to: usize, local: usize, value: Option<&Expression>| {
                    if !matches!(program.functions[to].locals.get(local), Some(Type::Function(_))) {
                        return;
                    }
                    let held = value.map_or(Some(Held::Many), |value| self.held(id, value));
                    let Some(held) = held else {
                        return;
                    };
                    let before = self.locals.get(&(to, local)).copied();
                    let after = if before.is_none_or(|before| before == held) { held } else { Held::Many };
                    if before != Some(after) {
                        self.locals.insert((to, local), after);
                        changed = true;
                    }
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
                    Node::Expression(Expression::Sorted(to, _, _, by)) => write(to.0, 0, Some(by)),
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
