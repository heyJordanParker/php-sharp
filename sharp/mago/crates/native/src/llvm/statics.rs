//! The statics of a class that only their first values set.
//!
//! A static that no code changes once the class is ready never lets go of what it holds. So code reads it with no lock,
//! and takes no holder of its own.

use inkwell::AtomicOrdering;
use inkwell::values::PointerValue;
use mago_hash::HashMap;
use mago_hash::HashSet;

use super::Failure;
use super::Writer;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::FunctionId;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::walk::Node;
use crate::walk::each_in;

/// The field that says the first values have run, and the one that holds why each use throws.
const READY: usize = 0;
const FAILURE: usize = 2;

/// What the program's code does with its statics.
pub(super) struct Statics {
    /// The class whose statics each function gives, after it ran their first values.
    gives: HashMap<usize, ClassId>,
    /// The statics that code changes later, each as its class and its field.
    changed: HashSet<(usize, usize)>,
}

impl Statics {
    pub(super) fn of(program: &Program) -> Self {
        let mut gives = HashMap::default();
        for (id, function) in program.functions.iter().enumerate() {
            if let Some(Statement::Return(Some(Expression::Statics(class)))) = function.body.last()
                && let Some(Statement::Set(_, Expression::Runtime("sharp_statics_enter", ..))) = function.body.first()
            {
                gives.insert(id, *class);
            }
        }
        let mut changed = HashSet::default();
        for (id, function) in program.functions.iter().enumerate() {
            let first = gives.get(&id).map(|class: &ClassId| class.0);
            each_in(&function.body, &mut |node| {
                let mut set = |class: &ClassId, field: usize| {
                    if program.classes[class.0].shared && first != Some(class.0) {
                        changed.insert((class.0, field));
                    }
                };
                match node {
                    Node::Expression(Expression::SetField(_, class, field, _)) => set(class, *field),
                    Node::Expression(Expression::Initialize(_, class, values)) => {
                        values.iter().for_each(|(field, _)| set(class, *field));
                    }
                    _ => {}
                }
                let mut place = node.changes();
                while let Some(Place::Element(outer, _)) = place {
                    place = Some(outer);
                }
                if let Some(Place::Field(_, class, field)) = place {
                    changed.insert((class.0, *field));
                }
            });
        }

        Self { gives, changed }
    }

    /// The class whose statics a call of the function gives.
    pub(super) fn given_by(&self, function: FunctionId) -> Option<ClassId> {
        self.gives.get(&function.0).copied()
    }

    /// Whether the static keeps its first value. Plain PHP writes those of its own classes by their names.
    pub(super) fn keeps(&self, program: &[crate::mir::Class], class: ClassId, field: usize) -> bool {
        program[class.0].shared && !program[class.0].numbered && !self.changed.contains(&(class.0, field))
    }
}

impl<'context> Writer<'context, '_, '_> {
    /// The statics of the class, which `first` gives where they are not ready, or where their first values threw.
    pub(super) fn ready_statics(
        &mut self,
        class: ClassId,
        first: FunctionId,
    ) -> Result<Option<PointerValue<'context>>, Failure> {
        let Some(statics) = self.shared(class) else {
            return Ok(None);
        };
        let pointer = self.context.ptr_type(inkwell::AddressSpace::default());
        let (looks, runs, ready) = (self.block("looks"), self.block("runs"), self.block("ready"));
        let flag = self.slot(statics, class, READY)?;
        let flag = self.builder.build_load(self.context.i8_type(), flag, "")?.into_int_value();
        if let Some(load) = flag.as_instruction() {
            load.set_atomic_ordering(AtomicOrdering::Acquire).map_err(|_| Failure::new("a load takes no ordering"))?;
        }
        let none = self.context.i8_type().const_zero();
        let is_ready = self.builder.build_int_compare(inkwell::IntPredicate::NE, flag, none, "")?;
        self.builder.build_conditional_branch(is_ready, looks, runs)?;
        self.builder.position_at_end(looks);
        let failure = self.slot(statics, class, FAILURE)?;
        let failure = self.builder.build_load(pointer, failure, "")?.into_pointer_value();
        let works = self.builder.build_is_null(failure, "")?;
        self.builder.build_conditional_branch(works, ready, runs)?;
        self.builder.position_at_end(runs);
        let call = self.builder.build_call(self.program_function(first.0), &[], "")?;
        self.result(call.try_as_basic_value().basic())?;
        self.builder.build_unconditional_branch(ready)?;
        self.builder.position_at_end(ready);

        Ok(Some(statics))
    }
}
