//! The loops of a function, whose checks run once before the first turn where they hold for every turn.
//!
//! A list that nothing in a loop changes keeps its place and its length, so the loop reads both once. A list the loop
//! writes in every turn becomes the slot's own before the first one. A loop that counts an `int` to a bound is written
//! twice where it reads lists by it: once with no check of an index, for a run whose first and last index are inside
//! each list, and once with every check, for any other run.

use inkwell::AddressSpace;
use inkwell::IntPredicate;
use inkwell::basic_block::BasicBlock;
use inkwell::values::IntValue;
use inkwell::values::PointerValue;

use super::Failure;
use super::Scope;
use super::Writer;
use super::borrow;
use super::borrow::Node;
use super::value_type;
use crate::mir::Binary;
use crate::mir::ClassId;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Statement;
use crate::mir::Type;

/// How much code a loop may hold to be written twice.
const TWICE: usize = 200;

/// The parts of a loop, as [`Statement::Loop`] holds them.
#[derive(Clone, Copy)]
pub(super) struct Turns<'body> {
    pub(super) condition: &'body Expression,
    pub(super) body: &'body [Statement],
    pub(super) step: &'body [Statement],
    pub(super) test_first: bool,
}

/// Where a value stands that code reads by a name alone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Held {
    Local(Local),
    /// The field of the object in the local.
    Field(Local, ClassId, usize),
}

impl Held {
    fn of(expression: &Expression) -> Option<Self> {
        match expression {
            Expression::At(_, value) => Self::of(value),
            Expression::Local(local) => Some(Self::Local(*local)),
            Expression::Field(object, class, index) => match Self::of(object)? {
                Self::Local(local) => Some(Self::Field(local, *class, *index)),
                Self::Field(..) => None,
            },
            _ => None,
        }
    }
}

/// A list whose place and length stay the same for as long as the loop around the code runs.
#[derive(Clone, Copy)]
pub(super) struct Header<'context> {
    list: Held,
    pub(super) start: PointerValue<'context>,
    pub(super) length: IntValue<'context>,
}

/// What the code of a loop being written needs no check for. The parts of the source are told apart by their address.
#[derive(Default)]
pub(super) struct Proven {
    /// The indexes that are inside the list they read.
    inside: Vec<*const Expression>,
    /// The operators that never overflow.
    exact: Vec<*const Expression>,
}

impl Proven {
    pub(super) fn is_inside(&self, index: &Expression) -> bool {
        self.inside.iter().any(|one| std::ptr::eq(*one, index))
    }

    pub(super) fn is_exact(&self, operator: &Expression) -> bool {
        self.exact.iter().any(|one| std::ptr::eq(*one, operator))
    }
}

/// What a loop changes.
struct Changes<'body> {
    /// The locals it writes, but for a list whose elements alone it writes.
    written: Vec<Local>,
    /// What the locals hold that it gives one value in each turn, before all that reads them.
    named: Vec<(Local, &'body Expression)>,
}

/// A loop that counts a local by a fixed step to a bound.
struct Counted<'body> {
    local: Local,
    bound: &'body Expression,
    /// Whether the bound is itself one of the numbers.
    reaches: bool,
    down: bool,
    /// Each index a check can go for, with the list it reads.
    indexes: Vec<(Held, &'body Expression)>,
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// Writes a loop.
    pub(super) fn turns(&mut self, turns: Turns<'body>) -> Result<(), Failure> {
        let after = self.block("after");
        let (alone, headers) = (self.alone.len(), self.headers.len());
        let lender = self.lender.as_ref().filter(|lender| !lender.jumps());
        // The collector reads and writes the locals of a paused body.
        let plain = lender.is_some() && self.coroutine.is_none();
        if !plain || (turns.test_first && !borrow::is_quiet(turns.condition)) {
            self.run(turns, turns.test_first, after)?;
            self.builder.position_at_end(after);
            return Ok(());
        }

        // The first turn is tested apart, so a loop that never runs does none of the work ahead of it.
        if turns.test_first {
            let first = self.block("first");
            let condition = self.condition(turns.condition)?;
            self.builder.build_conditional_branch(condition, first, after)?;
            self.builder.position_at_end(first);
        }
        for (local, element) in self.lists_to_own(turns) {
            self.hold_alone(self.locals[local.0], element)?;
            self.alone.push(local);
        }
        let changes = self.changes(turns);
        for list in self.steady_lists(turns, &changes) {
            let header = self.header(list)?;
            self.headers.push(header);
        }
        if let Some(counted) = self.counting_loop(turns, &changes) {
            let mut exact = Vec::new();
            let holds = self.holds_throughout(&counted, &changes, &mut exact)?;
            let (unchecked, checked) = (self.block("unchecked"), self.block("checked"));
            self.expect(holds, unchecked, checked)?;
            self.builder.position_at_end(unchecked);
            let inside = counted.indexes.iter().map(|(_, index)| std::ptr::from_ref(*index)).collect();
            let outer = std::mem::replace(&mut self.proven, Proven { inside, exact });
            self.run(turns, false, after)?;
            self.proven = outer;
            self.builder.position_at_end(checked);
        }
        self.run(turns, false, after)?;
        self.alone.truncate(alone);
        self.headers.truncate(headers);
        self.builder.position_at_end(after);

        Ok(())
    }

    /// Writes the turns of a loop, from a test of its condition where `tests` says so and else from its body.
    fn run(&mut self, turns: Turns<'body>, tests: bool, after: BasicBlock<'context>) -> Result<(), Failure> {
        let (test, turn, next) = (self.block("test"), self.block("turn"), self.block("next"));
        self.builder.build_unconditional_branch(if tests { test } else { turn })?;
        // A `??` in the condition may `continue` or `break` this loop.
        self.scopes.push(Scope::Loop { next, after });
        self.builder.position_at_end(test);
        let condition = self.condition(turns.condition)?;
        self.builder.build_conditional_branch(condition, turn, after)?;
        self.builder.position_at_end(turn);
        self.end_if_timed_out()?;
        if self.statements(turns.body)? {
            self.builder.build_unconditional_branch(next)?;
        }
        self.builder.position_at_end(next);
        if self.statements(turns.step)? {
            self.builder.build_unconditional_branch(test)?;
        }
        self.scopes.pop();

        Ok(())
    }

    /// The place and the length of the list, where the loop around the code reads them once.
    pub(super) fn known(&self, list: &Expression) -> Option<Header<'context>> {
        let list = Held::of(list)?;

        self.headers.iter().find(|header| header.list == list).copied()
    }

    /// The lists the loop needs to be the only holder of before its first turn, so that it writes them where they are.
    fn lists_to_own(&self, turns: Turns<'body>) -> Vec<(Local, Element)> {
        let lists = borrow::written_alone(turns.condition, turns.body, turns.step).into_iter();
        let lent = |local: Local| self.lender.as_ref().is_some_and(|lender| lender.local(local));

        lists
            .filter(|local| !self.alone.contains(local) && !lent(*local))
            .filter_map(|local| match self.types[local.0] {
                Type::List(element) => Some((local, element)),
                _ => None,
            })
            .collect()
    }

    fn changes(&self, turns: Turns<'body>) -> Changes<'body> {
        let mut changes = Changes { written: Vec::new(), named: Vec::new() };
        let mut names = |local: Local, value: &'body Expression| {
            if self.lender.as_ref().is_some_and(|lender| lender.is_fixed(local)) {
                changes.named.push((local, value));
            }
        };
        turns.each(&mut |node| {
            match node {
                Node::Expression(Expression::SetElement(place, ..))
                    if matches!(place.as_ref(), Place::Local(local) if self.alone.contains(local)) =>
                {
                    return;
                }
                Node::Expression(Expression::Assign(local, value)) => names(*local, value.as_ref()),
                Node::Statement(Statement::Set(local, value)) => names(*local, value),
                _ => {}
            }
            borrow::each_written(node, &mut |local| changes.written.push(local));
        });

        changes
    }

    /// Whether what stands there is the same in every turn.
    fn is_steady(&self, held: Held, expression: &Expression, changes: &Changes<'_>) -> bool {
        match held {
            Held::Local(local) => !changes.written.contains(&local),
            Held::Field(local, class, index) => {
                !changes.written.contains(&local)
                    && !self.classes[class.0].late.iter().any(|unset| unset.field == index)
                    && self.lender.as_ref().is_some_and(|lender| lender.lends(expression))
            }
        }
    }

    fn type_at(&self, held: Held) -> Type {
        match held {
            Held::Local(local) => self.types[local.0],
            Held::Field(_, class, index) => self.classes[class.0].fields[index],
        }
    }

    /// The lists the loop reads that stay as they are, but for those a loop around it knows already.
    fn steady_lists(&self, turns: Turns<'body>, changes: &Changes<'body>) -> Vec<Held> {
        let mut found: Vec<Held> = Vec::new();
        turns.each(&mut |node| {
            let list = match node {
                Node::Expression(Expression::Index(list, ..) | Expression::Count(list)) => {
                    Held::of(list).filter(|held| self.is_steady(*held, list, changes))
                }
                Node::Expression(Expression::SetElement(place, ..)) => match place.as_ref() {
                    Place::Local(local) => {
                        (!changes.written.contains(local)).then_some(Held::Local(*local))
                    }
                    _ => None,
                },
                _ => None,
            };
            if let Some(list) = list
                && !found.contains(&list)
                && !self.headers.iter().any(|header| header.list == list)
                && matches!(self.type_at(list), Type::List(_))
            {
                found.push(list);
            }
        });

        found
    }

    /// Reads the value that stands there, or zero where the object that holds it is null. No code of the loop reads a
    /// null's, and the code ahead of the loop runs also where a turn would have seen that it is null.
    fn read_held(&self, held: Held) -> Result<inkwell::values::BasicValueEnum<'context>, Failure> {
        let (local, class, index) = match held {
            Held::Local(local) => return self.load(local.0),
            Held::Field(local, class, index) => (local, class, index),
        };
        let object = self.load(local.0)?.into_pointer_value();
        let kind = value_type(self.context, self.classes[class.0].fields[index]);
        let (reads, goes_on) = (self.block("reads"), self.block("goes_on"));
        let from = self.current()?;
        let there = self.builder.build_is_not_null(object, "")?;
        self.expect(there, reads, goes_on)?;
        self.builder.position_at_end(reads);
        let slot = self.slot(object, class, index)?;
        let value = self.builder.build_load(kind, slot, "")?;
        self.tag(value, super::Memory::Field(self.families[class.0], index))?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);
        let phi = self.builder.build_phi(kind, "")?;
        phi.add_incoming(&[(&value, reads), (&kind.const_zero(), from)]);

        Ok(phi.as_basic_value())
    }

    fn header(&self, held: Held) -> Result<Header<'context>, Failure> {
        let (integer, pointer) = (self.context.i64_type(), self.context.ptr_type(AddressSpace::default()));
        let list = self.read_held(held)?.into_pointer_value();
        let (reads, goes_on) = (self.block("reads"), self.block("goes_on"));
        let from = self.current()?;
        let there = self.builder.build_is_not_null(list, "")?;
        self.expect(there, reads, goes_on)?;
        self.builder.position_at_end(reads);
        let (start, length) = self.elements(list)?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);
        let starts = self.builder.build_phi(pointer, "")?;
        starts.add_incoming(&[(&start, reads), (&pointer.const_null(), from)]);
        let lengths = self.builder.build_phi(integer, "")?;
        lengths.add_incoming(&[(&length, reads), (&integer.const_zero(), from)]);
        let (start, length) = (starts.as_basic_value().into_pointer_value(), lengths.as_basic_value().into_int_value());

        Ok(Header { list: held, start, length })
    }

    /// The loop as one that counts, where that takes a check from it.
    fn counting_loop(&self, turns: Turns<'body>, changes: &Changes<'body>) -> Option<Counted<'body>> {
        let Expression::Binary(operator, Type::Int, local, bound) = borrow::without_site(turns.condition) else {
            return None;
        };
        let (reaches, down) = match operator {
            Binary::Less => (false, false),
            Binary::LessOrEqual => (true, false),
            Binary::Greater => (false, true),
            Binary::GreaterOrEqual => (true, true),
            _ => return None,
        };
        let Expression::Local(local) = borrow::without_site(local) else {
            return None;
        };
        let (stepped, next) = match turns.step {
            [Statement::Set(stepped, next)] => (stepped, next),
            [Statement::Evaluate(step)] => match borrow::without_site(step) {
                Expression::Assign(stepped, next) => (stepped, next.as_ref()),
                _ => return None,
            },
            _ => return None,
        };
        let Expression::Binary(direction, Type::Int, from, by) = borrow::without_site(next) else {
            return None;
        };
        let by = matches!(borrow::without_site(by), Expression::Int(by) if *by > 0);
        let direction = matches!((direction, down), (Binary::Add, false) | (Binary::Subtract, true));
        let writes = changes.written.iter().filter(|written| *written == local).count();
        if !turns.test_first
            || !by
            || !direction
            || stepped != local
            || *borrow::without_site(from) != Expression::Local(*local)
            || writes != 1
            || self.follows(bound, *local, changes, 0) != Some(false)
        {
            return None;
        }
        let mut size = 0;
        let mut indexes = Vec::new();
        turns.each(&mut |node| {
            size += 1;
            let (list, index) = match node {
                Node::Expression(Expression::Index(list, index, _)) => (Held::of(list), index),
                Node::Expression(Expression::SetElement(place, index, _)) => match place.as_ref() {
                    Place::Local(local) => (Some(Held::Local(*local)), index),
                    _ => return,
                },
                // A loop inside this one takes most of the time, and is written twice itself.
                Node::Statement(Statement::Loop { .. } | Statement::Try { .. }) => {
                    size += TWICE;
                    return;
                }
                _ => return,
            };
            if let Some(list) = list.filter(|list| self.headers.iter().any(|header| header.list == *list))
                && self.follows(index, *local, changes, 0).is_some()
            {
                indexes.push((list, index.as_ref()));
            }
        });

        (size <= TWICE && !indexes.is_empty()).then_some(Counted { local: *local, bound, reaches, down, indexes })
    }

    /// Whether the number moves evenly with the counted local, or stays the same in every turn. None for any other.
    fn follows(&self, number: &Expression, counted: Local, changes: &Changes<'body>, depth: usize) -> Option<bool> {
        if depth > 8 {
            return None;
        }
        let follows = |number| self.follows(number, counted, changes, depth + 1);
        match number {
            Expression::At(_, value) | Expression::Assign(_, value) => follows(value),
            Expression::Int(_) => Some(false),
            Expression::Local(local) if *local == counted => Some(true),
            Expression::Local(local) => match changes.named.iter().find(|(named, _)| named == local) {
                Some((_, value)) => follows(value),
                None => (self.types[local.0] == Type::Int && !changes.written.contains(local)).then_some(false),
            },
            Expression::Field(..) => {
                let held = Held::of(number)?;

                (self.type_at(held) == Type::Int && self.is_steady(held, number, changes)).then_some(false)
            }
            Expression::Count(list) => self.known(list).map(|_| false),
            Expression::Binary(Binary::Add | Binary::Subtract, Type::Int, one, two) => {
                Some(follows(one)? | follows(two)?)
            }
            Expression::Binary(Binary::Multiply, Type::Int, one, two) => match (follows(one)?, follows(two)?) {
                (true, true) => None,
                (one, two) => Some(one | two),
            },
            _ => None,
        }
    }

    /// Whether each index is inside its list in every turn. One that moves evenly is where the first and the last are.
    fn holds_throughout(
        &self,
        counted: &Counted<'body>,
        changes: &Changes<'body>,
        exact: &mut Vec<*const Expression>,
    ) -> Result<IntValue<'context>, Failure> {
        let mut holds = self.context.bool_type().const_int(1, false);
        let first = self.load(counted.local.0)?.into_int_value();
        let bound = self.number_at(counted.bound, (counted.local, first), changes, &mut holds, &mut Vec::new())?;
        let one = first.get_type().const_int(1, false);
        // The first turn runs, so the bound has a number before it.
        let last = match (counted.reaches, counted.down) {
            (true, _) => bound,
            (false, false) => self.builder.build_int_sub(bound, one, "")?,
            (false, true) => self.builder.build_int_add(bound, one, "")?,
        };
        for (list, index) in &counted.indexes {
            let Some(header) = self.headers.iter().find(|header| header.list == *list) else {
                continue;
            };
            for end in [first, last] {
                let index = self.number_at(index, (counted.local, end), changes, &mut holds, exact)?;
                let inside = self.builder.build_int_compare(IntPredicate::ULT, index, header.length, "")?;
                holds = self.builder.build_and(holds, inside, "")?;
            }
        }

        Ok(holds)
    }

    /// The number a turn works out in which the counted local is `at`. `holds` is false once an operator overflows.
    fn number_at(
        &self,
        number: &Expression,
        at: (Local, IntValue<'context>),
        changes: &Changes<'body>,
        holds: &mut IntValue<'context>,
        exact: &mut Vec<*const Expression>,
    ) -> Result<IntValue<'context>, Failure> {
        Ok(match number {
            Expression::At(_, value) | Expression::Assign(_, value) => self.number_at(value, at, changes, holds, exact)?,
            Expression::Local(local) if *local == at.0 => at.1,
            Expression::Local(local) => match changes.named.iter().find(|(named, _)| named == local) {
                Some((_, value)) => self.number_at(value, at, changes, holds, exact)?,
                None => self.load(local.0)?.into_int_value(),
            },
            Expression::Int(value) => self.context.i64_type().const_int(value.cast_unsigned(), true),
            Expression::Count(list) => match self.known(list) {
                Some(header) => header.length,
                None => return Err(Failure::new("a loop counts a list it does not know")),
            },
            Expression::Binary(operator, _, one, two) => {
                let one = self.number_at(one, at, changes, holds, exact)?;
                let two = self.number_at(two, at, changes, holds, exact)?;
                let intrinsic = match operator {
                    Binary::Add => "llvm.sadd.with.overflow",
                    Binary::Subtract => "llvm.ssub.with.overflow",
                    _ => "llvm.smul.with.overflow",
                };
                let (value, overflows) = self.overflowing(intrinsic, one, two)?;
                *holds = self.builder.build_and(*holds, self.builder.build_not(overflows, "")?, "")?;
                exact.push(std::ptr::from_ref(number));
                value
            }
            _ => match Held::of(number) {
                Some(held) => self.read_held(held)?.into_int_value(),
                None => return Err(Failure::new("a loop counts by a value of another kind")),
            },
        })
    }
}

impl<'body> Turns<'body> {
    fn each(self, found: &mut dyn FnMut(Node<'body>)) {
        borrow::each(self.condition, found);
        borrow::each_in(self.body, found);
        borrow::each_in(self.step, found);
    }
}
