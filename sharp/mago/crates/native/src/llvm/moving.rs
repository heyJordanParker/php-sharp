//! Keeps how long a list of numbers is in a register while a loop adds elements to it and takes them away, as a stack
//! does. A call that grows the list, and what reads it once the loop is done, get its length back from there.

use inkwell::AddressSpace;
use inkwell::values::IntValue;
use inkwell::values::PointerValue;

use super::Failure;
use super::Memory;
use super::Writer;
use super::borrow;
use super::borrow::Node;
use super::layouts;
use super::loops::Header;
use super::loops::Held;
use super::loops::Turns;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Statement;
use crate::mir::Type;

/// A list whose length a loop changes, with a slot of the function for each word of it.
#[derive(Clone, Copy)]
pub(super) struct Moving<'context> {
    local: Local,
    start: PointerValue<'context>,
    pub length: PointerValue<'context>,
    /// How many elements it has room for, or 0 where it has another holder too.
    pub room: PointerValue<'context>,
    /// Whether the local is its only holder.
    pub alone: PointerValue<'context>,
}

/// How often code names a list, and how often it does so to read or write an element, or to add or take one.
#[derive(Default)]
struct Names {
    all: Vec<Local>,
    known: Vec<Local>,
    changed: Vec<Local>,
}

impl Names {
    fn find(&mut self, node: Node<'_>) {
        let Self { all, known, changed } = self;
        borrow::each_named(node, &mut |local| all.push(local));
        match node {
            Node::Expression(Expression::Index(list, ..) | Expression::Count(list)) => {
                if let Expression::Local(local) = borrow::without_site(list) {
                    known.push(*local);
                }
            }
            Node::Expression(Expression::SetElement(place, ..)) => {
                if let Place::Local(local) = place.as_ref() {
                    known.push(*local);
                }
            }
            Node::Expression(Expression::Mutate(symbol, place, _, Some(_)))
                if symbol.starts_with("sharp_list_remove_at_") =>
            {
                if let Place::Local(local) = place.as_ref() {
                    changed.push(*local);
                }
            }
            Node::Statement(Statement::Append(Place::Local(local), _)) => changed.push(*local),
            // It is no list until it is given another value.
            Node::Statement(Statement::End(local)) => all.push(*local),
            _ => {}
        }
    }

    /// Whether the code does more with the list than the words of it a loop keeps are enough for.
    fn needs(&self, list: Local) -> bool {
        let times = |among: &[Local]| among.iter().filter(|local| **local == list).count();

        times(&self.all) != times(&self.known) + times(&self.changed)
    }
}

/// Whether the statement alone does more with the list than the words of it a loop keeps are enough for.
fn needs(statement: &Statement, list: Local) -> bool {
    let mut names = Names::default();
    borrow::each_statement(statement, &mut |node| names.find(node));

    names.needs(list)
}

/// Whether each statement that [`needs`] the list stands in a branch, which most turns pass by, and holds no other.
fn needs_seldom(statements: &[Statement], list: Local, in_branch: bool) -> bool {
    statements.iter().filter(|statement| needs(statement, list)).all(|statement| match statement {
        Statement::If { condition, then, otherwise } => {
            let mut names = Names::default();
            borrow::each(condition, &mut |node| names.find(node));

            !names.needs(list) && needs_seldom(then, list, true) && needs_seldom(otherwise, list, true)
        }
        Statement::Set(..) | Statement::Evaluate(_) | Statement::Clear(_) => in_branch,
        _ => false,
    })
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// The lists of numbers that the loop adds to or takes from, and mostly does no more with than read and write
    /// elements.
    pub(super) fn lists_to_move(&self, turns: Turns<'body>) -> Vec<Local> {
        let mut names = Names::default();
        turns.each(&mut |node| names.find(node));
        let mut lists = names.changed.clone();
        lists.sort_unstable_by_key(|local| local.0);
        lists.dedup();
        let seldom = |list: Local| {
            let mut around = Names::default();
            borrow::each(turns.condition, &mut |node| around.find(node));

            !around.needs(list) && needs_seldom(turns.body, list, false) && needs_seldom(turns.step, list, false)
        };
        let numbers = |list: Local| matches!(self.types[list.0], Type::List(element) if element != Element::Counted && element != Element::Mixed);
        lists.retain(|list| {
            numbers(*list)
                && (!names.needs(*list) || seldom(*list))
                && self.moving_of(*list).is_none()
                && self.lender.as_ref().is_some_and(|lender| !lender.local(*list))
        });

        if self.queues { Vec::new() } else { lists }
    }

    /// Has the lists that the statement needs whole say their lengths, and gives them to be read again after it.
    pub(super) fn made_whole(&mut self, statement: &Statement) -> Result<Vec<Moving<'context>>, Failure> {
        if self.moving.is_empty()
            || !matches!(statement, Statement::Set(..) | Statement::Evaluate(_) | Statement::Clear(_))
        {
            return Ok(Vec::new());
        }
        let whole: Vec<_> = self.moving.extract_if(.., |moving| needs(statement, moving.local)).collect();
        for moving in &whole {
            self.has_moved(*moving)?;
        }

        Ok(whole)
    }

    pub(super) fn moving_of(&self, local: Local) -> Option<Moving<'context>> {
        self.moving.iter().find(|moving| moving.local == local).copied()
    }

    pub(super) fn moving_in(&self, slot: PointerValue<'context>) -> Option<Moving<'context>> {
        self.moving.iter().find(|moving| self.locals[moving.local.0] == slot).copied()
    }

    /// Reads the words of the list ahead of a loop that moves it.
    pub(super) fn moves_from_here(&self, local: Local) -> Result<Moving<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default()).into();
        let integer = self.context.i64_type().into();
        let moving = Moving {
            local,
            start: self.room(pointer)?,
            length: self.room(integer)?,
            room: self.room(integer)?,
            alone: self.room(self.context.bool_type().into())?,
        };
        self.moved_again(moving)?;

        Ok(moving)
    }

    /// Reads the words of the list again, after a call changed it.
    pub(super) fn moved_again(&self, moving: Moving<'context>) -> Result<(), Failure> {
        let integer = self.context.i64_type();
        let Header { start, length, .. } = self.read_header(Held::Local(moving.local))?;
        self.builder.build_store(moving.start, start)?;
        self.builder.build_store(moving.length, length)?;
        self.builder.build_store(moving.room, integer.const_zero())?;
        self.builder.build_store(moving.alone, self.context.bool_type().const_zero())?;
        let list = self.load(moving.local.0)?.into_pointer_value();
        let (asks, keeps, goes_on) = (self.block("asks"), self.block("keeps"), self.block("goes_on"));
        self.expect(self.builder.build_is_not_null(list, "")?, asks, goes_on)?;
        self.builder.position_at_end(asks);
        self.builder.build_conditional_branch(self.held_alone(list)?, keeps, goes_on)?;
        self.builder.position_at_end(keeps);
        self.builder.build_store(moving.room, self.room_of(list)?)?;
        self.builder.build_store(moving.alone, self.context.bool_type().const_all_ones())?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    /// Has the list say its length again, which only the loop knew. One with another holder is as it was.
    pub(super) fn has_moved(&self, moving: Moving<'context>) -> Result<(), Failure> {
        let (says, goes_on) = (self.block("says"), self.block("goes_on"));
        self.builder.build_conditional_branch(self.moves_alone(moving)?, says, goes_on)?;
        self.builder.position_at_end(says);
        let list = self.load(moving.local.0)?.into_pointer_value();
        let place = self.builder.build_struct_gep(layouts::list(self.context), list, 3, "")?;
        let length = self.builder.build_load(self.context.i64_type(), moving.length, "")?;
        self.tag_store(self.builder.build_store(place, length)?, Memory::Length)?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    pub(super) fn moves_alone(&self, moving: Moving<'context>) -> Result<IntValue<'context>, Failure> {
        Ok(self.builder.build_load(self.context.bool_type(), moving.alone, "")?.into_int_value())
    }

    /// Where the list starts and how long it is now.
    pub(super) fn moved_to(&self, moving: Moving<'context>) -> Result<Header<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let start = self.builder.build_load(pointer, moving.start, "")?.into_pointer_value();
        let length = self.builder.build_load(self.context.i64_type(), moving.length, "")?.into_int_value();

        Ok(Header { list: Held::Local(moving.local), start, length })
    }

    /// Where the list in the slot starts, and how long it is.
    pub(super) fn elements_in(
        &self,
        slot: PointerValue<'context>,
        list: PointerValue<'context>,
    ) -> Result<(PointerValue<'context>, IntValue<'context>), Failure> {
        let Some(moving) = self.moving_in(slot) else {
            return self.elements(list);
        };
        let header = self.moved_to(moving)?;

        Ok((header.start, header.length))
    }

    /// How many elements the list in the slot has room for, which is 0 for one of a loop with another holder.
    pub(super) fn room_in(
        &self,
        slot: PointerValue<'context>,
        list: PointerValue<'context>,
    ) -> Result<IntValue<'context>, Failure> {
        let Some(moving) = self.moving_in(slot) else {
            return self.room_of(list);
        };

        Ok(self.builder.build_load(self.context.i64_type(), moving.room, "")?.into_int_value())
    }

    /// Writes how long the list in the slot is now.
    pub(super) fn set_length(
        &self,
        slot: PointerValue<'context>,
        list: PointerValue<'context>,
        length: IntValue<'context>,
    ) -> Result<(), Failure> {
        if let Some(moving) = self.moving_in(slot) {
            self.builder.build_store(moving.length, length)?;
            return Ok(());
        }
        let place = self.builder.build_struct_gep(layouts::list(self.context), list, 3, "")?;

        self.tag_store(self.builder.build_store(place, length)?, Memory::Length)
    }
}
