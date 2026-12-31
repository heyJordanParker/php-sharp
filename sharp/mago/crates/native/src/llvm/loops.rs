//! The loops of a function, whose checks run once before the first turn where they hold for every turn.
//!
//! A list that nothing in a loop changes keeps its place and its length, so the loop reads both once. A list the loop
//! writes in every turn becomes the slot's own before the first one. A loop that counts an `int` to a bound is written
//! twice where it reads lists by it: once with no check of an index, for a run whose first and last index are inside
//! each list, and once with every check, for any other run. The first one also reads a list that a list holds at an index
//! that stays, as `rows[row]` does while a loop counts the columns, once.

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
use super::letters;
use super::value_type;
use crate::mir::Binary;
use crate::mir::ClassId;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Statement;
use crate::mir::Type;

/// How much code a loop may hold to be written twice.
const TWICE: usize = 200;
/// The turns of a loop that is short.
const SHORT: i64 = 16;
/// How many expressions a condition has at most that is written twice.
const TESTED_APART: usize = 60;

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
    /// The list that the list in the local holds at the number that another local holds, or 0, and this number more.
    Row(Local, Option<Local>, i64),
}

impl Held {
    fn of(expression: &Expression) -> Option<Self> {
        match expression {
            Expression::At(_, value) => Self::of(value),
            Expression::Local(local) => Some(Self::Local(*local)),
            // Code that writes an element names its object first.
            Expression::Assign(_, value) => Self::of(value),
            Expression::Field(object, class, index) => match Self::of(object)? {
                Self::Local(local) => Some(Self::Field(local, *class, *index)),
                Self::Field(..) | Self::Row(..) => None,
            },
            Expression::Index(list, index, Type::List(_)) => match borrow::without_site(list) {
                Expression::Local(list) => Self::row(*list, index),
                _ => None,
            },
            _ => None,
        }
    }

    fn row(list: Local, index: &Expression) -> Option<Self> {
        let (at, more) = match borrow::without_site(index) {
            Expression::Int(at) => (None, *at),
            Expression::Local(local) => (Some(*local), 0),
            Expression::Within(index, _) => return Self::row(list, index),
            Expression::Binary(operator @ (Binary::Add | Binary::Subtract), Type::Int, one, two) => {
                match (borrow::without_site(one), borrow::without_site(two)) {
                    (Expression::Local(local), Expression::Int(by @ 0..=0xffff)) => {
                        (Some(*local), if *operator == Binary::Add { *by } else { -by })
                    }
                    _ => return None,
                }
            }
            _ => return None,
        };

        Some(Self::Row(list, at, more))
    }

    /// Where the list at the place stands.
    fn at(place: &Place) -> Option<Self> {
        match place {
            Place::Local(local) => Some(Self::Local(*local)),
            Place::Field(object, class, index) => match Self::of(object)? {
                Self::Local(local) => Some(Self::Field(local, *class, *index)),
                Self::Field(..) | Self::Row(..) => None,
            },
            Place::Element(outer, index) => match outer.as_ref() {
                Place::Local(list) => Self::row(*list, index),
                _ => None,
            },
        }
    }
}

/// A list whose place and length stay the same for as long as the loop around the code runs.
#[derive(Clone, Copy)]
pub(super) struct Header<'context> {
    pub(super) list: Held,
    pub(super) start: PointerValue<'context>,
    pub(super) length: IntValue<'context>,
}

/// A list that another list holds at an index that stays, as a loop finds it.
#[derive(Clone, Copy)]
struct Row {
    held: Held,
    /// Whether the loop writes a row of the same list.
    owns: bool,
    /// Whether the loop may write this row.
    is_written: bool,
}

/// The method a call in a loop runs, of an object that is the same in every turn.
#[derive(Clone, Copy)]
pub(super) struct Target<'context> {
    object: Held,
    slot: usize,
    method: PointerValue<'context>,
}

/// What the code of a loop being written needs no check for. The parts of the source are told apart by their address.
#[derive(Default)]
pub(super) struct Proven {
    /// The indexes that are inside the list they read.
    inside: Vec<*const Expression>,
    /// The operators that never overflow.
    exact: Vec<*const Expression>,
    /// The lists with room for all that the loop adds to them.
    roomy: Vec<Local>,
}

impl Proven {
    pub(super) fn is_inside(&self, index: &Expression) -> bool {
        self.inside.iter().any(|one| std::ptr::eq(*one, index))
    }

    pub(super) fn has_room(&self, list: Local) -> bool {
        self.roomy.contains(&list)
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
    /// The fields it writes, where it runs no code but its own, so each other field stays as it is. None where it may
    /// run any.
    fields: Option<Vec<(ClassId, usize)>>,
    /// Whether it may leave in the first of a few turns.
    is_short: bool,
}

/// A local that a loop only steps towards the other side of its condition, so it stays between what the two are before
/// the first turn.
struct Mover<'body> {
    local: Local,
    other: &'body Expression,
    /// Whether the condition also holds where both sides are the same number.
    reaches: bool,
    down: bool,
}

/// How a number moves with a counted local.
#[derive(Clone, Copy, PartialEq)]
enum Follows {
    /// It is the same in every turn.
    Stays,
    /// It goes by as many times as much.
    Evenly,
    /// It never turns back, as a part of the local does.
    OneWay,
}

/// A local that the condition says is below a number that stays, and that the loop gives any other in a turn.
struct Capped<'body> {
    local: Local,
    end: &'body Expression,
}

/// A loop that counts a local, or two towards one another.
struct Counted<'body> {
    movers: Vec<Mover<'body>>,
    /// Each index a check can go for, with the list it reads and the place of the local it moves with.
    indexes: Vec<(Held, &'body Expression, usize)>,
    /// The steps that never overflow, as the number is less than another one before each.
    steps: Vec<*const Expression>,
    /// The lists each turn adds at most one element to.
    filled: Vec<Local>,
    /// The indexes that are never above a number, whatever the turn, with the list each reads.
    ranged: Vec<(Held, &'body Expression, u64)>,
    /// The indexes that are never above a local the condition was just asked of, with the list each reads and the number
    /// that the condition says the local is below.
    capped: Vec<(Held, &'body Expression, &'body Expression)>,
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// Writes a loop.
    pub(super) fn turns(&mut self, turns: Turns<'body>) -> Result<(), Failure> {
        let after = self.block("after");
        let (alone, headers) = (self.alone.len(), self.headers.len());
        let lender = self.lender.as_ref().filter(|lender| !lender.jumps());
        // The collector reads and writes the locals of a paused body.
        let plain = lender.is_some() && self.coroutine.is_none();
        if !plain || (turns.test_first && !tests_apart(turns.condition)) {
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
        let aliases = self.aliases.len();
        self.aliases.extend(self.aliases_in(turns));
        let fields = self.fields_written(turns);
        for (local, element) in self.lists_to_own(turns) {
            self.hold_alone(self.locals[local.0], element)?;
            self.alone.push(Held::Local(local));
        }
        for (list, element) in self.fields_to_own(turns, fields.as_deref()) {
            self.own_field(list, element)?;
            self.alone.push(list);
        }
        self.alone.extend(self.own_lists(turns));
        let growing = self.growing.len();
        for local in self.texts_to_grow(turns) {
            self.growing.push(self.grows_from_here(local)?);
        }
        let moving = self.moving.len();
        if !self.lender.as_ref().is_none_or(borrow::Lender::catches) && !jumps_far(turns) {
            for local in self.lists_to_move(turns) {
                self.moving.push(self.moves_from_here(local)?);
            }
        }
        // The texts and the lists say their lengths once the loop is done.
        let ends = self.growing.len() > growing || self.moving.len() > moving;
        let (after, done) = if ends { (self.block("done"), after) } else { (after, after) };
        let changes = self.changes(turns, fields);
        let walks = self.walks.len();
        let walk = self.walk_of(turns, &changes.written)?;
        self.walks.extend(walk);
        for list in self.steady_lists(turns, &changes) {
            let header = self.header(list)?;
            self.headers.push(header);
        }
        let targets = self.targets.len();
        for (object, slot) in self.steady_objects(turns, &changes) {
            let method = self.method_ahead(object, slot)?;
            self.targets.push(Target { object, slot, method });
        }
        let rows = self.steady_rows(turns, &changes);
        self.rows = rows.iter().map(|row| row.held).collect();
        let counted = self.counting_loop(turns, &changes);
        self.rows.clear();
        if let Some(counted) = counted {
            let (own, known) = (self.alone.len(), self.headers.len());
            let (unchecked, checked) = (self.block("unchecked"), self.block("checked"));
            for row in &rows {
                let header = self.row_ahead(*row, checked)?;
                self.headers.push(header);
            }
            let mut exact = counted.steps.clone();
            let holds = self.holds_throughout(&counted, &changes, &mut exact)?;
            self.expect(holds, unchecked, checked)?;
            self.builder.position_at_end(unchecked);
            self.alone.extend(rows.iter().filter(|row| row.is_written).map(|row| row.held));
            let ranged = counted.ranged.iter().map(|(_, index, _)| std::ptr::from_ref(*index));
            let capped = counted.capped.iter().map(|(_, index, _)| std::ptr::from_ref(*index));
            let followed = counted.indexes.iter().map(|(_, index, _)| std::ptr::from_ref(*index));
            let inside = followed.chain(ranged).chain(capped).collect();
            let outer = std::mem::replace(&mut self.proven, Proven { inside, exact, roomy: counted.filled });
            self.run(turns, false, after)?;
            self.proven = outer;
            self.alone.truncate(own);
            self.headers.truncate(known);
            self.builder.position_at_end(checked);
        }
        self.run(turns, false, after)?;
        if after != done {
            self.builder.position_at_end(after);
            for grown in self.growing.split_off(growing) {
                self.grew(grown)?;
            }
            for moved in self.moving.split_off(moving) {
                self.has_moved(moved)?;
            }
            self.builder.build_unconditional_branch(done)?;
        }
        self.alone.truncate(alone);
        self.headers.truncate(headers);
        self.targets.truncate(targets);
        self.aliases.truncate(aliases);
        self.walks.truncate(walks);
        self.builder.position_at_end(done);

        Ok(())
    }

    /// Writes the turns of a loop, from a test of its condition where `tests` says so and else from its body.
    fn run(&mut self, turns: Turns<'body>, tests: bool, after: BasicBlock<'context>) -> Result<(), Failure> {
        let mut tests = tests;
        // Each of a few turns has its own code, so a processor learns which way each of them goes.
        for _ in 0..few(turns) {
            let test = self.turn(turns, tests, after, true)?;
            self.builder.position_at_end(test);
            tests = true;
        }
        self.turn(turns, tests, after, false)?;

        Ok(())
    }

    /// Writes one turn, which goes on at its own test, or at the block it gives where another turn is `ahead`.
    fn turn(
        &mut self,
        turns: Turns<'body>,
        tests: bool,
        after: BasicBlock<'context>,
        ahead: bool,
    ) -> Result<BasicBlock<'context>, Failure> {
        let (test, turn, next) = (self.block("test"), self.block("turn"), self.block("next"));
        let onward = if ahead { self.block("onward") } else { test };
        self.builder.build_unconditional_branch(if tests { test } else { turn })?;
        // A `??` in the condition may `continue` or `break` this loop.
        self.scopes.push(Scope::Loop { next, after });
        self.builder.position_at_end(test);
        let condition = match self.walks_on(turns.condition)? {
            Some(goes_on) => goes_on,
            None => self.condition(turns.condition)?,
        };
        self.builder.build_conditional_branch(condition, turn, after)?;
        self.builder.position_at_end(turn);
        self.end_if_timed_out()?;
        if self.statements(turns.body)? {
            self.builder.build_unconditional_branch(next)?;
        }
        self.builder.position_at_end(next);
        if self.statements(turns.step)? {
            self.builder.build_unconditional_branch(onward)?;
        }
        self.scopes.pop();

        Ok(onward)
    }

    /// The method in the slot of the object, where the loop around the code reads it once.
    pub(super) fn target(&self, object: &Expression, slot: usize) -> Option<PointerValue<'context>> {
        if self.targets.is_empty() {
            return None;
        }
        let object = self.stands_at(object)?;

        self.targets.iter().find(|target| target.object == object && target.slot == slot).map(|target| target.method)
    }

    /// The objects the loop calls a method of that are the same in every turn, with the slot of the method.
    fn steady_objects(&self, turns: Turns<'body>, changes: &Changes<'body>) -> Vec<(Held, usize)> {
        let mut found: Vec<(Held, usize)> = Vec::new();
        turns.each(&mut |node| {
            let Node::Expression(Expression::Invoke(slot, _, arguments)) = node else {
                return;
            };
            let Some(object) = arguments.first() else {
                return;
            };
            if let Some(held) = self.stands_at(object)
                && self.is_steady(held, object, changes)
                && !found.contains(&(held, *slot))
                && self.target(object, *slot).is_none()
            {
                found.push((held, *slot));
            }
        });

        found
    }

    /// Reads the method in the slot of the object ahead of a loop, or null where the object is.
    fn method_ahead(&self, held: Held, slot: usize) -> Result<PointerValue<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let object = self.read_held(held)?.into_pointer_value();
        let (reads, goes_on) = (self.block("reads"), self.block("goes_on"));
        let from = self.current()?;
        let there = self.builder.build_is_not_null(object, "")?;
        self.expect(there, reads, goes_on)?;
        self.builder.position_at_end(reads);
        let method = self.method(object, slot)?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);
        let phi = self.builder.build_phi(pointer, "")?;
        phi.add_incoming(&[(&method, reads), (&pointer.const_null(), from)]);

        Ok(phi.as_basic_value().into_pointer_value())
    }

    /// Where the value stands, by the local that held its object before the loop.
    fn stands_at(&self, expression: &Expression) -> Option<Held> {
        Held::of(expression).map(|held| self.before(held))
    }

    /// Where the list at the place stands, by the local that held its object before the loop.
    pub(super) fn held_at(&self, place: &Place) -> Option<Held> {
        Held::at(place).map(|held| self.before(held))
    }

    fn before(&self, held: Held) -> Held {
        let Held::Field(local, class, index) = held else {
            return held;
        };
        let other = self.aliases.iter().find(|(alias, _)| *alias == local);

        Held::Field(other.map_or(local, |(_, other)| *other), class, index)
    }

    /// The locals that hold in each turn what another one does that the loop never writes, with that one.
    fn aliases_in(&self, turns: Turns<'body>) -> Vec<(Local, Local)> {
        let (mut written, mut named) = (Vec::new(), Vec::new());
        turns.each(&mut |node| {
            borrow::each_written(node, &mut |local| written.push(local));
            let (Node::Expression(Expression::Assign(local, value)), Some(lender)) = (node, &self.lender) else {
                return;
            };
            if let Expression::Local(other) = borrow::without_site(value)
                && lender.is_fixed(*local)
                && lender.local(*local)
            {
                named.push((*local, *other));
            }
        });
        named.retain(|(_, other)| !written.contains(other));

        named
    }

    /// The place and the length of the list, where the loop around the code reads them once.
    pub(super) fn known(&self, list: &Expression) -> Option<Header<'context>> {
        let Some(header) = self.steady(list) else {
            let Some(Held::Local(local)) = self.stands_at(list) else {
                return None;
            };

            return self.moved_to(self.moving_of(local)?).ok();
        };

        Some(header)
    }

    /// As [`Self::known`], of a list that no turn of the loop changes.
    fn steady(&self, list: &Expression) -> Option<Header<'context>> {
        let list = self.stands_at(list)?;

        self.headers.iter().find(|header| header.list == list).copied()
    }

    /// The lists the loop needs to be the only holder of before its first turn, so that it writes them where they are.
    fn lists_to_own(&self, turns: Turns<'body>) -> Vec<(Local, Element)> {
        let lists = borrow::written_alone(turns.condition, turns.body, turns.step).into_iter();
        let lent = |local: Local| self.lender.as_ref().is_some_and(|lender| lender.local(local));

        lists
            .filter(|local| !self.alone.contains(&Held::Local(*local)) && !lent(*local))
            .filter_map(|local| match self.types[local.0] {
                Type::List(element) => Some((local, element)),
                _ => None,
            })
            .collect()
    }

    /// The lists in fields that the loop writes and that nothing else ever holds, whatever else the loop runs.
    fn own_lists(&self, turns: Turns<'body>) -> Vec<Held> {
        let (mut locals, mut found) = (Vec::new(), Vec::new());
        turns.each(&mut |node| {
            borrow::each_written(node, &mut |local| locals.push(local));
            if let Node::Expression(Expression::SetElement(place, ..)) = node
                && let Some(held @ Held::Field(_, class, index)) = self.held_at(place)
                && !self.makes
                && self.field_of(class, index).is_long
                && !self.alone.contains(&held)
                && !found.contains(&held)
            {
                found.push(held);
            }
        });
        found.retain(|held| matches!(held, Held::Field(local, ..) if !locals.contains(local)));

        found
    }

    /// The texts the loop only adds to, one text at a time, which mostly is a character.
    fn texts_to_grow(&self, turns: Turns<'body>) -> Vec<Local> {
        // Code that goes on elsewhere after what the loop throws, or after a jump out of a loop around it, would read a
        // length that only the loop knew.
        if self.lender.as_ref().is_none_or(borrow::Lender::catches) || jumps_far(turns) {
            return Vec::new();
        }
        let (mut named, mut added, mut grown): (Vec<Local>, Vec<Local>, Vec<Local>) = Default::default();
        turns.each(&mut |node| {
            if let Node::Expression(Expression::Local(local)) = node {
                named.push(*local);
            }
            borrow::each_written(node, &mut |local| named.push(local));
            let set = match node {
                Node::Statement(Statement::Set(local, value)) => Some((local, value)),
                Node::Statement(Statement::Evaluate(value)) => match borrow::without_site(value) {
                    Expression::Assign(local, value) => Some((local, value.as_ref())),
                    _ => None,
                },
                _ => None,
            };
            if let Some((local, value)) = set
                && let Some((text, parts)) = letters::added_to(value)
                && text == *local
            {
                // The text itself, and the write of it.
                added.extend([text, text]);
                grown.push(text);
                if !letters::go_apart(&parts) {
                    named.push(text);
                }
            }
        });
        grown.sort_unstable_by_key(|local| local.0);
        grown.dedup();
        let times = |among: &[Local], text: Local| among.iter().filter(|local| **local == text).count();
        grown.retain(|text| {
            times(&named, *text) == times(&added, *text)
                && self.growing.iter().all(|other| other.local != *text)
                && self.lender.as_ref().is_some_and(|lender| !lender.local(*text))
        });

        grown
    }

    /// The lists that lists of the loop hold at an index that stays, where the loop changes numbers alone.
    fn steady_rows(&self, turns: Turns<'body>, changes: &Changes<'body>) -> Vec<Row> {
        if changes.fields.is_none() {
            return Vec::new();
        }
        let is_steady =
            |row: Held| matches!(row, Held::Row(_, at, _) if at.is_none_or(|at| !changes.written.contains(&at)));
        let (mut found, mut written) = (Vec::new(), Vec::new());
        turns.each(&mut |node| {
            let row = match node {
                Node::Expression(Expression::Index(list, ..) | Expression::Count(list)) => Held::of(list),
                Node::Expression(Expression::SetElement(place, ..)) => {
                    if let Place::Element(outer, _) = place.as_ref()
                        && let Place::Local(list) = outer.as_ref()
                    {
                        written.push((*list, Held::at(place).filter(|row| is_steady(*row))));
                    }

                    Held::at(place)
                }
                _ => None,
            };
            if let Some(row) = row
                && is_steady(row)
                && !found.contains(&row)
            {
                found.push(row);
            }
        });
        let own = |row: Held| {
            let same = |list: &Local| matches!(row, Held::Row(of, ..) if of == *list);
            let owns = written.iter().any(|(list, _)| same(list));
            // A write at another index gives the list a copy of a row that has another holder.
            let is_written = written.iter().any(|(list, into)| same(list) && into.is_none_or(|into| into == row));

            Row { held: row, owns, is_written }
        };

        found.into_iter().map(own).collect()
    }

    /// Reads the row ahead of a loop, and goes to `refused` where there is none, or where a list the loop changes has
    /// another holder.
    fn row_ahead(&self, row: Row, refused: BasicBlock<'context>) -> Result<Header<'context>, Failure> {
        let Held::Row(list, at, more) = row.held else {
            return Err(Failure::new("a row of no list"));
        };
        let (integer, pointer) = (self.context.i64_type(), self.context.ptr_type(AddressSpace::default()));
        let when = |holds: IntValue<'context>| {
            let goes_on = self.block("goes_on");
            self.expect(holds, goes_on, refused)?;
            self.builder.position_at_end(goes_on);

            Ok::<(), Failure>(())
        };
        let there = |list: PointerValue<'context>, owns: bool| {
            when(self.builder.build_is_not_null(list, "")?)?;

            if owns { when(self.held_alone(list)?) } else { Ok(()) }
        };
        let list = self.load(list.0)?.into_pointer_value();
        there(list, row.owns)?;
        let (start, length) = self.elements(list)?;
        let at = match at {
            Some(at) => self.load(at.0)?.into_int_value(),
            None => integer.const_zero(),
        };
        let at = self.builder.build_int_add(at, integer.const_int(more.cast_unsigned(), true), "")?;
        when(self.builder.build_int_compare(IntPredicate::ULT, at, length, "")?)?;
        // SAFETY: the list has the index.
        let place = unsafe { self.builder.build_in_bounds_gep(pointer, start, &[at], "")? };
        let held = self.builder.build_load(pointer, place, "")?;
        self.tag(held, super::Memory::of_element(Element::Counted))?;
        let held = held.into_pointer_value();
        there(held, row.is_written)?;
        let (start, length) = self.elements(held)?;

        Ok(Header { list: row.held, start, length })
    }

    /// Whether the expression gives a number, or a `bool`.
    fn is_number(&self, expression: &Expression) -> bool {
        let number = |kind: Type| !kind.is_counted();
        match expression {
            Expression::At(_, value) => self.is_number(value),
            Expression::Int(_)
            | Expression::Float(_)
            | Expression::Bool(_)
            | Expression::Unary(..)
            | Expression::And(..)
            | Expression::Or(..)
            | Expression::Count(_)
            | Expression::TextLength(_)
            | Expression::IntToFloat(_)
            | Expression::FloatToInt(_) => true,
            Expression::Local(local) => number(self.types[local.0]),
            Expression::Binary(_, kind, ..) | Expression::Index(_, _, kind) => number(*kind),
            Expression::Field(_, class, index) => number(self.classes[class.0].fields[*index]),
            Expression::Conditional(_, one, two) => self.is_number(one) && self.is_number(two),
            _ => false,
        }
    }

    /// The fields the loop writes, or none where it may run code of another function, or let an object go. It changes
    /// numbers alone then.
    fn fields_written(&self, turns: Turns<'body>) -> Option<Vec<(ClassId, usize)>> {
        let (mut written, mut other) = (Vec::new(), false);
        let number = |local: &Local| !self.types[local.0].is_counted() && self.types[local.0] != Type::Mixed;
        let list_of_numbers = |held: Held| matches!(self.type_at(held), Type::List(Element::Word | Element::Byte));
        // A row that only gives a number or its length has no other holder for it.
        let mut rows: Vec<*const Expression> = Vec::new();
        turns.each(&mut |node| {
            if let Node::Expression(Expression::Index(list, ..) | Expression::Count(list)) = node
                && matches!(Held::of(list), Some(Held::Row(..)))
            {
                rows.push(std::ptr::from_ref(borrow::without_site(list)));
            }
        });
        turns.each(&mut |node| {
            let own = match node {
                Node::Begin | Node::End => true,
                Node::Statement(Statement::Set(local, _)) => number(local),
                Node::Statement(statement) => matches!(
                    statement,
                    Statement::Line(_)
                        | Statement::Evaluate(_)
                        | Statement::If { .. }
                        | Statement::Loop { .. }
                        | Statement::Break(_)
                        | Statement::Continue(_)
                ),
                Node::Expression(expression) => match expression {
                    Expression::Int(_)
                    | Expression::Float(_)
                    | Expression::Bool(_)
                    | Expression::Local(_)
                    | Expression::At(..)
                    | Expression::Unary(..)
                    | Expression::And(..)
                    | Expression::Or(..)
                    | Expression::Conditional(..)
                    | Expression::Then(..)
                    | Expression::Field(..)
                    | Expression::Count(_)
                    | Expression::TextLength(_)
                    | Expression::Within(..)
                    | Expression::Numbers(..)
                    | Expression::Number(..)
                    | Expression::IntToFloat(_)
                    | Expression::FloatToInt(_) => true,
                    Expression::Assign(local, _) => {
                        number(local) || self.aliases.iter().any(|(alias, _)| alias == local)
                    }
                    Expression::Replace(local, _) => number(local),
                    Expression::Binary(_, kind, ..) | Expression::Index(_, _, kind) => {
                        !kind.is_counted() || rows.iter().any(|row| std::ptr::eq(*row, expression))
                    }
                    Expression::SetField(_, class, index, _) => {
                        let kind = self.classes[class.0].fields[*index];
                        written.push((*class, *index));
                        !kind.is_counted() && kind != Type::Mixed
                    }
                    Expression::SetElement(place, _, value) => match self.held_at(place) {
                        Some(Held::Row(..)) => self.is_number(value),
                        held => held.is_some_and(list_of_numbers),
                    },
                    _ => false,
                },
            };
            other |= !own;
        });

        (!other).then_some(written)
    }

    /// Whether the two name the same field of an object, whose class may be one above or below the other's.
    fn is_field(&self, one: (ClassId, usize), other: (ClassId, usize)) -> bool {
        self.families[one.0.0] == self.families[other.0.0] && one.1 == other.1
    }

    /// The lists in fields that the loop writes, where it runs no other code that could come to hold one.
    fn fields_to_own(&self, turns: Turns<'body>, written: Option<&[(ClassId, usize)]>) -> Vec<(Held, Element)> {
        let Some(written) = written else {
            return Vec::new();
        };
        let mut locals = Vec::new();
        let mut found: Vec<(Held, Element)> = Vec::new();
        turns.each(&mut |node| {
            borrow::each_written(node, &mut |local| locals.push(local));
            if let Node::Expression(Expression::SetElement(place, ..)) = node
                && let Some(held @ Held::Field(_, class, index)) = self.held_at(place)
                && let Type::List(element) = self.type_at(held)
                && !self.alone.contains(&held)
                && !found.iter().any(|(other, _)| *other == held)
                && !self.classes[class.0].late.iter().any(|unset| unset.field == index)
                && !written.iter().any(|field| self.is_field(*field, (class, index)))
            {
                found.push((held, element));
            }
        });
        found.retain(|(held, _)| matches!(held, Held::Field(local, ..) if !locals.contains(local)));

        found
    }

    /// Makes the field the only holder of the list in it, unless the object is null.
    fn own_field(&self, held: Held, element: Element) -> Result<(), Failure> {
        let Held::Field(local, class, index) = held else {
            return Ok(());
        };
        let object = self.load(local.0)?.into_pointer_value();
        let (owns, goes_on) = (self.block("owns"), self.block("goes_on"));
        self.expect(self.builder.build_is_not_null(object, "")?, owns, goes_on)?;
        self.builder.position_at_end(owns);
        self.hold_alone(self.slot(object, class, index)?, element)?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    fn changes(&self, turns: Turns<'body>, fields: Option<Vec<(ClassId, usize)>>) -> Changes<'body> {
        let mut changes = Changes { written: Vec::new(), named: Vec::new(), fields, is_short: is_short(turns) };
        let mut names = |local: Local, value: &'body Expression| {
            if self.lender.as_ref().is_some_and(|lender| lender.is_fixed(local)) {
                changes.named.push((local, value));
            }
        };
        turns.each(&mut |node| {
            match node {
                Node::Expression(Expression::SetElement(place, ..))
                    if self.held_at(place).is_some_and(|held| self.alone.contains(&held)) =>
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
                    && (!self.makes && !changes.is_short && self.field_of(class, index).is_long
                        || self.lender.as_ref().is_some_and(|lender| lender.lends(expression))
                        || changes
                            .fields
                            .as_ref()
                            .is_some_and(|written| !written.iter().any(|field| self.is_field(*field, (class, index)))))
            }
            // Only a loop that found the row first knows it, as [`Self::row_ahead`] does.
            Held::Row(..) => false,
        }
    }

    fn type_at(&self, held: Held) -> Type {
        match held {
            Held::Local(local) => self.types[local.0],
            Held::Field(_, class, index) => self.classes[class.0].fields[index],
            Held::Row(list, ..) => self.types[list.0],
        }
    }

    /// The lists the loop reads that stay as they are, but for those a loop around it knows already.
    fn steady_lists(&self, turns: Turns<'body>, changes: &Changes<'body>) -> Vec<Held> {
        let mut found: Vec<Held> = Vec::new();
        turns.each(&mut |node| {
            let list = match node {
                Node::Expression(Expression::Index(list, ..) | Expression::Count(list)) => {
                    self.stands_at(list).filter(|held| self.is_steady(*held, list, changes))
                }
                Node::Expression(Expression::SetElement(place, ..)) => match self.held_at(place) {
                    Some(Held::Local(local)) => (!changes.written.contains(&local)).then_some(Held::Local(local)),
                    held => held.filter(|held| self.alone.contains(held)),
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
            Held::Row(..) => return Err(Failure::new("a row is read before the loop that finds it")),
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
        if let Held::Local(local) = held
            && let Some(moving) = self.moving_of(local)
        {
            return self.moved_to(moving);
        }

        self.read_header(held)
    }

    /// Reads where the list starts and how long it is from the list itself, or zero for null.
    pub(super) fn read_header(&self, held: Held) -> Result<Header<'context>, Failure> {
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
        // Each part of an `&&` runs once the parts before it hold.
        let mut parts = Vec::new();
        conjuncts(turns.condition, &mut parts);
        let movers = parts.iter().enumerate().filter(|_| turns.test_first).find_map(|(place, part)| {
            let movers = self.movers(turns, changes, part);

            (!movers.is_empty()).then_some((place, movers))
        });
        let (place, movers) = movers.unwrap_or_default();
        let caps: Vec<(usize, Capped<'body>)> = parts
            .iter()
            .enumerate()
            .filter(|_| turns.test_first)
            .filter_map(|(place, part)| Some((place, self.capped(changes, part)?)))
            .collect();

        let mut steps = Vec::new();
        let (mut indexes, mut ranged, mut capped) = (Vec::new(), Vec::new(), Vec::new());
        let mut size = 0;
        let mut find = |node: Node<'body>, moved: &[bool], written: &[Local], asked: usize| {
            size += 1;
            let (list, index) = match node {
                Node::Expression(Expression::Index(list, index, _)) => (self.stands_at(list), index),
                Node::Expression(Expression::SetElement(place, index, _)) => (self.held_at(place), index),
                // A loop inside this one takes most of the time, and is written twice itself.
                Node::Statement(Statement::Loop { .. } | Statement::Try { .. }) => {
                    size += TWICE;
                    return;
                }
                _ => return,
            };
            let is_known =
                |list: &Held| self.rows.contains(list) || self.headers.iter().any(|header| header.list == *list);
            let Some(list) = list.filter(is_known) else {
                return;
            };
            let followed = movers
                .iter()
                .zip(moved)
                .position(|(mover, moved)| !moved && self.follows(index, mover.local, changes, 0).is_some());
            if let Some(mover) = followed {
                indexes.push((list, index.as_ref(), mover));
            } else if let Some((_, cap)) = caps
                .iter()
                .find(|(place, cap)| *place < asked && !written.contains(&cap.local) && is_up_to(index, cap.local))
                && self.spans.is_not_below_zero(index)
            {
                capped.push((list, index.as_ref(), cap.end));
            } else if let Some(most) = self.spans.most(index) {
                ranged.push((list, index.as_ref(), most));
            }
        };
        let mut moved = vec![false; movers.len()];
        let mut written = Vec::new();
        for (at, part) in parts.iter().enumerate().skip(1) {
            let moved = if at > place { moved.clone() } else { vec![true; movers.len()] };
            borrow::each(part, &mut |node| find(node, &moved, &written, at));
        }
        for statement in turns.body {
            borrow::each_statement(statement, &mut |node| {
                borrow::each_written(node, &mut |local| written.push(local));
            });
            for (mover, moved) in movers.iter().zip(&mut moved) {
                borrow::each_statement(statement, &mut |node| {
                    borrow::each_written(node, &mut |local| *moved |= local == mover.local);
                });
            }
            borrow::each_statement(statement, &mut |node| find(node, &moved, &written, parts.len()));
        }
        for mover in movers.iter().filter(|mover| !mover.reaches) {
            let mut written = Vec::new();
            turns.each(&mut |node| written.extend(step_of(node, mover.local)));
            // A second step in a turn starts from a number the condition has not seen.
            if let [Some((number, 1))] = written[..] {
                steps.push(std::ptr::from_ref(number));
            }
        }

        // Of a short loop only what one comparison says is worth asking ahead of it.
        let (movers, indexes, steps) = if changes.is_short { Default::default() } else { (movers, indexes, steps) };
        let filled = if movers.is_empty() { Vec::new() } else { self.filled(turns) };
        let takes = !(indexes.is_empty() && filled.is_empty() && ranged.is_empty() && capped.is_empty());

        (size <= TWICE && takes).then_some(Counted { movers, indexes, steps, filled, ranged, capped })
    }

    /// The local that the condition says is below a number which is the same in every turn.
    fn capped(&self, changes: &Changes<'body>, condition: &'body Expression) -> Option<Capped<'body>> {
        let (local, end) = match borrow::without_site(condition) {
            Expression::Binary(Binary::Less, Type::Int, local, end)
            | Expression::Binary(Binary::Greater, Type::Int, end, local) => (local, end.as_ref()),
            _ => return None,
        };
        let Expression::Local(local) = *borrow::without_site(local) else {
            return None;
        };

        (self.follows(end, local, changes, 0) == Some(Follows::Stays)).then_some(Capped { local, end })
    }

    /// The lists made with room for what a loop adds, which each turn of this one adds at most one element to.
    fn filled(&self, turns: Turns<'body>) -> Vec<Local> {
        let mut added: Vec<Local> = Vec::new();
        turns.each(&mut |node| {
            if let Node::Statement(Statement::Append(Place::Local(list), _)) = node {
                added.push(*list);
            }
        });
        let mut once = Vec::new();
        once_in(turns.body, &mut once);
        once.retain(|list| {
            self.alone.contains(&Held::Local(*list))
                && self.with_room.contains(list)
                && added.iter().filter(|other| *other == list).count() == 1
        });

        once
    }

    /// The locals on the sides of the condition that the loop only steps towards the other side.
    fn movers(&self, turns: Turns<'body>, changes: &Changes<'body>, condition: &'body Expression) -> Vec<Mover<'body>> {
        let Expression::Binary(operator, Type::Int, left, right) = borrow::without_site(condition) else {
            return Vec::new();
        };
        let (reaches, falls) = match operator {
            Binary::Less => (false, false),
            Binary::LessOrEqual => (true, false),
            Binary::Greater => (false, true),
            Binary::GreaterOrEqual => (true, true),
            _ => return Vec::new(),
        };
        // The local a side is, where each write of it is a step towards the other side.
        let steps = |side: &Expression, down: bool| {
            let Expression::Local(local) = borrow::without_site(side) else {
                return None;
            };
            let mut written = Vec::new();
            turns.each(&mut |node| written.extend(step_of(node, *local)));
            let towards = |step: &Option<(&Expression, i64)>| step.is_some_and(|(_, by)| (by < 0) == down);

            (!written.is_empty() && written.iter().all(towards)).then_some(*local)
        };
        // The local a side is, where each write of it is a part of what it was, and the other side is not below 0.
        let halves = |side: &Expression, other: &Expression, down: bool| {
            let (Expression::Local(local), Expression::Int(0..), true) =
                (borrow::without_site(side), borrow::without_site(other), down)
            else {
                return None;
            };
            let (mut written, mut parts) = (0, 0);
            turns.each(&mut |node| {
                borrow::each_written(node, &mut |held| written += usize::from(held == *local));
                parts += usize::from(is_part_of(node, *local, changes));
            });

            (written > 0 && written == parts).then_some(*local)
        };
        let sides = [(left, right, falls), (right, left, !falls)];
        let mut movers = Vec::new();
        for (side, other, down) in sides {
            let Some(local) = steps(side, down).or_else(|| halves(side, other, down)) else {
                continue;
            };
            if steps(other, !down).is_some() || self.follows(other, local, changes, 0) == Some(Follows::Stays) {
                movers.push(Mover { local, other, reaches, down });
            }
        }

        movers
    }

    /// How the number moves with the counted local. None for one that may turn back.
    fn follows(&self, number: &Expression, counted: Local, changes: &Changes<'body>, depth: usize) -> Option<Follows> {
        if depth > 8 {
            return None;
        }
        let follows = |number| self.follows(number, counted, changes, depth + 1);
        match number {
            Expression::At(_, value) | Expression::Assign(_, value) => follows(value),
            Expression::Int(_) => Some(Follows::Stays),
            Expression::Local(local) if *local == counted => Some(Follows::Evenly),
            Expression::Local(local) => match changes.named.iter().find(|(named, _)| named == local) {
                Some((_, value)) => follows(value),
                None => {
                    (self.types[local.0] == Type::Int && !changes.written.contains(local)).then_some(Follows::Stays)
                }
            },
            Expression::Field(..) => {
                let held = self.stands_at(number)?;

                (self.type_at(held) == Type::Int && self.is_steady(held, number, changes)).then_some(Follows::Stays)
            }
            Expression::Count(list) => {
                let is_row = self.stands_at(list).is_some_and(|list| self.rows.contains(&list));

                (is_row || self.steady(list).is_some()).then_some(Follows::Stays)
            }
            Expression::Binary(Binary::Add | Binary::Subtract, Type::Int, one, two) => {
                match (follows(one)?, follows(two)?) {
                    (Follows::Stays, other) | (other, Follows::Stays) => Some(other),
                    (Follows::Evenly, Follows::Evenly) => Some(Follows::Evenly),
                    _ => None,
                }
            }
            Expression::Binary(Binary::Multiply, Type::Int, one, two) => match (follows(one)?, follows(two)?) {
                (Follows::Stays, other) | (other, Follows::Stays) => Some(other),
                _ => None,
            },
            Expression::Binary(Binary::Divide, Type::Int, one, by)
                if matches!(borrow::without_site(by), Expression::Int(2..)) =>
            {
                Some(match follows(one)? {
                    Follows::Stays => Follows::Stays,
                    _ => Follows::OneWay,
                })
            }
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
        let one = self.context.i64_type().const_int(1, false);
        let mut ends = Vec::with_capacity(counted.movers.len());
        for mover in &counted.movers {
            let first = self.load(mover.local.0)?.into_int_value();
            // The other side is read as it is before the first turn, also where the loop steps it too.
            let other = match borrow::without_site(mover.other) {
                Expression::Local(local) => self.load(local.0)?.into_int_value(),
                other => self.number_at(other, (mover.local, first), changes, &mut holds, &mut Vec::new())?,
            };
            // The first turn runs, so there is a number between the two sides.
            let last = match (mover.reaches, mover.down) {
                (true, _) => other,
                (false, false) => self.builder.build_int_sub(other, one, "")?,
                (false, true) => self.builder.build_int_add(other, one, "")?,
            };
            ends.push((mover.local, [first, last]));
        }
        for list in &counted.filled {
            let [start, end] = ends[0].1;
            let turns = if counted.movers[0].down {
                self.builder.build_int_sub(start, end, "")?
            } else {
                self.builder.build_int_sub(end, start, "")?
            };
            let slot = self.locals[list.0];
            let list = self.load(list.0)?.into_pointer_value();
            let (_, length) = self.elements_in(slot, list)?;
            let room = self.room_in(slot, list)?;
            let some = self.builder.build_int_compare(IntPredicate::SLT, length, room, "")?;
            let left = self.builder.build_int_sub(room, length, "")?;
            let enough = self.builder.build_int_compare(IntPredicate::ULT, turns, left, "")?;
            holds = self.builder.build_and(holds, self.builder.build_and(some, enough, "")?, "")?;
        }
        for (list, index, mover) in &counted.indexes {
            let Some(header) = self.headers.iter().find(|header| header.list == *list) else {
                continue;
            };
            let (local, ends) = ends[*mover];
            for end in ends {
                let index = self.number_at(index, (local, end), changes, &mut holds, exact)?;
                let inside = self.builder.build_int_compare(IntPredicate::ULT, index, header.length, "")?;
                holds = self.builder.build_and(holds, inside, "")?;
            }
        }
        for (list, _, most) in &counted.ranged {
            let Some(header) = self.headers.iter().find(|header| header.list == *list) else {
                continue;
            };
            let most = self.context.i64_type().const_int(*most, false);
            let inside = self.builder.build_int_compare(IntPredicate::ULT, most, header.length, "")?;
            holds = self.builder.build_and(holds, inside, "")?;
        }
        for (list, _, end) in &counted.capped {
            let Some(header) = self.headers.iter().find(|header| header.list == *list) else {
                continue;
            };
            // The end stays, so it names no local that the loop counts.
            let nowhere = (Local(usize::MAX), one);
            let end = self.number_at(end, nowhere, changes, &mut holds, &mut Vec::new())?;
            let inside = self.builder.build_int_compare(IntPredicate::SLE, end, header.length, "")?;
            holds = self.builder.build_and(holds, inside, "")?;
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
            Expression::At(_, value) | Expression::Assign(_, value) => {
                self.number_at(value, at, changes, holds, exact)?
            }
            Expression::Local(local) if *local == at.0 => at.1,
            Expression::Local(local) => match changes.named.iter().find(|(named, _)| named == local) {
                Some((_, value)) => self.number_at(value, at, changes, holds, exact)?,
                None => self.load(local.0)?.into_int_value(),
            },
            Expression::Int(value) => self.context.i64_type().const_int(value.cast_unsigned(), true),
            Expression::Count(list) => match self.steady(list) {
                Some(header) => header.length,
                None => return Err(Failure::new("a loop counts a list it does not know")),
            },
            Expression::Binary(operator, _, one, two) => {
                let one = self.number_at(one, at, changes, holds, exact)?;
                let two = self.number_at(two, at, changes, holds, exact)?;
                if *operator == Binary::Divide {
                    return Ok(self.builder.build_int_signed_div(one, two, "")?);
                }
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
            _ => match self.stands_at(number) {
                Some(held) => self.read_held(held)?.into_int_value(),
                None => return Err(Failure::new("a loop counts by a value of another kind")),
            },
        })
    }
}

impl<'body> Turns<'body> {
    pub(super) fn each(self, found: &mut dyn FnMut(Node<'body>)) {
        borrow::each(self.condition, found);
        borrow::each_in(self.body, found);
        borrow::each_in(self.step, found);
    }
}

/// The locals the function sets to a new list with room for what a loop adds to it.
pub(super) fn made_with_room(function: &Function) -> Vec<Local> {
    let mut found = Vec::new();
    borrow::each_in(&function.body, &mut |node| {
        if let Node::Statement(Statement::Set(local, value)) = node
            && let Expression::Runtime(symbol, ..) = borrow::without_site(value)
            && borrow::ROOMS.iter().any(|made| symbol.starts_with(made))
        {
            found.push(*local);
        }
    });

    found
}

/// The lists that the statements add to outside of a loop among them.
pub(super) fn once_in(statements: &[Statement], found: &mut Vec<Local>) {
    for statement in statements {
        match statement {
            Statement::Append(Place::Local(list), _) => found.push(*list),
            Statement::If { then, otherwise, .. } => {
                once_in(then, found);
                once_in(otherwise, found);
            }
            _ => {}
        }
    }
}

/// Adds the parts of an `&&`, in the order they run, or the condition itself.
fn conjuncts<'body>(condition: &'body Expression, parts: &mut Vec<&'body Expression>) {
    match borrow::without_site(condition) {
        Expression::And(one, two) => {
            conjuncts(one, parts);
            conjuncts(two, parts);
        }
        _ => parts.push(condition),
    }
}

/// Whether the index is the local, or less than it by a number the source writes.
fn is_up_to(index: &Expression, local: Local) -> bool {
    match borrow::without_site(index) {
        Expression::Local(held) => *held == local,
        Expression::Binary(Binary::Subtract, Type::Int, from, by) => {
            *borrow::without_site(from) == Expression::Local(local)
                && matches!(borrow::without_site(by), Expression::Int(0..))
        }
        _ => false,
    }
}

/// Whether the node gives the local a part of what it was, or of a little less: a half of it is no farther from 0.
fn is_part_of(node: Node<'_>, local: Local, changes: &Changes<'_>) -> bool {
    let (held, next) = match node {
        Node::Expression(Expression::Assign(held, next) | Expression::Replace(held, next)) => (held, next.as_ref()),
        Node::Statement(Statement::Set(held, next)) => (held, next),
        _ => return false,
    };
    let mut next = borrow::without_site(next);
    if let Expression::Local(named) = next
        && let Some((_, value)) = changes.named.iter().find(|(other, _)| other == named)
    {
        next = borrow::without_site(value);
    }
    let Expression::Binary(Binary::Divide, Type::Int, from, by) = next else {
        return false;
    };

    *held == local && matches!(borrow::without_site(by), Expression::Int(2..)) && is_up_to(from, local)
}

/// Where the node writes the local: the number it adds to the local's own, with the operator that does, or none for a
/// write of any other number.
fn step_of(node: Node<'_>, local: Local) -> Vec<Option<(&Expression, i64)>> {
    let mut written = Vec::new();
    borrow::each_written(node, &mut |held| {
        if held == local {
            written.push(None);
        }
    });
    let next = match node {
        Node::Expression(Expression::Assign(_, next) | Expression::Replace(_, next)) => next.as_ref(),
        Node::Statement(Statement::Set(_, next)) => next,
        _ => return written,
    };
    let next = borrow::without_site(next);
    let Expression::Binary(operator @ (Binary::Add | Binary::Subtract), Type::Int, from, by) = next else {
        return written;
    };
    let (Expression::Local(from), Expression::Int(by @ 1..)) = (borrow::without_site(from), borrow::without_site(by))
    else {
        return written;
    };
    if *from == local {
        let by = if *operator == Binary::Add { *by } else { -by };
        written.fill(Some((next, by)));
    }

    written
}

/// Whether the condition is short enough to be written twice, for the first turn and for the others, and does not leave
/// the loop itself. One that multiplies is no short one: the turn mostly goes on with the same product, which LLVM works
/// out once only where the condition stands right ahead of the turn.
fn tests_apart(condition: &Expression) -> bool {
    let (mut size, mut is_whole) = (0, false);
    borrow::each(condition, &mut |node| {
        size += usize::from(!matches!(node, Node::Expression(Expression::At(..))));
        is_whole |= matches!(
            node,
            Node::Expression(Expression::Leave(..) | Expression::Binary(Binary::Multiply, Type::Float, ..))
        );
    });

    !is_whole && size <= TESTED_APART
}

/// How many turns are written one after another ahead of the loop: all of one that counts a few, as over a list the
/// program writes out, where a turn has a choice to make and is no long one.
fn few(turns: Turns<'_>) -> usize {
    let Expression::Binary(Binary::Less, Type::Int, _, end) = borrow::without_site(turns.condition) else {
        return 0;
    };
    let Expression::Int(end @ 2..=FEW) = *borrow::without_site(end) else {
        return 0;
    };
    let (mut size, mut has_choice, mut has_loop) = (0, false, false);
    turns.each(&mut |node| {
        size += 1;
        has_choice |= matches!(node, Node::Statement(Statement::If { .. }));
        has_loop |=
            matches!(node, Node::Statement(Statement::Loop { .. } | Statement::ForEach { .. } | Statement::Try { .. }));
    });
    let turns = usize::try_from(end).unwrap_or_default();

    if has_choice && !has_loop && size * turns <= FEW_NODES { turns } else { 0 }
}

/// The most turns that [`few`] gives, and the most nodes of all of them.
const FEW: i64 = 8;
const FEW_NODES: usize = 1200;

/// Whether code of the loop leaves another loop than the one right around it.
fn jumps_far(turns: Turns<'_>) -> bool {
    let mut jumps = false;
    turns.each(&mut |node| {
        jumps |= matches!(node, Node::Statement(Statement::Break(1..) | Statement::Continue(1..)));
    });

    jumps
}

/// Whether the loop runs a few turns at most and may leave before the last of them, so what is done ahead of the first
/// for all of them would take longer than the turns that run.
fn is_short(turns: Turns<'_>) -> bool {
    let is_end = |value: &Expression| matches!(borrow::without_site(value), Expression::Int(end) if end.abs() <= SHORT);
    let ends = matches!(borrow::without_site(turns.condition),
        Expression::Binary(_, Type::Int, one, two) if is_end(one) || is_end(two));
    let mut leaves = false;
    turns.each(&mut |node| {
        leaves |= matches!(node, Node::Statement(Statement::Return(_) | Statement::Break(_)));
    });

    ends && leaves
}
