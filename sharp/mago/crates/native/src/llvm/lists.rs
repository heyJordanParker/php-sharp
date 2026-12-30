//! The reads and the writes of a `List`, which compiled code does itself where the list is where it can.
//!
//! A list with one holder and room for an element takes it in place. The runtime gives every other list anew: a copy of
//! one with other holders, and one with more room. So a local's list stays in a register, and a loop reads where it
//! starts once.

use inkwell::AddressSpace;
use inkwell::AtomicOrdering;
use inkwell::IntPredicate;
use inkwell::types::BasicTypeEnum;
use inkwell::types::StructType;
use inkwell::values::BasicValue;
use inkwell::values::BasicValueEnum;
use inkwell::values::IntValue;
use inkwell::values::PointerValue;

use super::Failure;
use super::Memory;
use super::Writer;
use super::borrow;
use super::is_mixed;
use super::layouts;
use super::value_type;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Type;

/// Where [`layouts::list`] holds each part of a list.
const START: u32 = 2;
const LENGTH: u32 = 3;
const CAPACITY: u32 = 4;

/// What the runtime names each [`Element`] in its functions.
pub(super) fn name_of(element: Element) -> &'static str {
    match element {
        Element::Word => "words",
        Element::Byte => "bytes",
        Element::Counted => "references",
        Element::Mixed => "mixed",
        Element::Flat(flat) => flat_name(flat.words()),
    }
}

/// What the runtime names the lists of elements of so many words.
fn flat_name(words: usize) -> &'static str {
    ["flat1", "flat2", "flat3", "flat4", "flat5", "flat6", "flat7", "flat8"][words - 1]
}

/// One holder in an object's first word, as sharp/runtime counts them, above what its cycle collector keeps.
pub(super) const HOLDER: u64 = 1 << 29;

/// The bit of the word that says nothing ever frees the object.
pub(super) const LASTING: u64 = 1 << 61;

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// The first element's address and the number of elements of the list `object`.
    pub(super) fn elements(
        &self,
        object: PointerValue<'context>,
    ) -> Result<(PointerValue<'context>, IntValue<'context>), Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let start = self.builder.build_struct_gep(layouts::list(self.context), object, START, "")?;
        let start = Memory::Start.read(self.context, self.builder.build_load(pointer, start, "")?)?;

        Ok((start.into_pointer_value(), self.part(object, LENGTH, Memory::Length)?))
    }

    fn part(
        &self,
        object: PointerValue<'context>,
        part: u32,
        memory: Memory<'context>,
    ) -> Result<IntValue<'context>, Failure> {
        let slot = self.builder.build_struct_gep(layouts::list(self.context), object, part, "")?;
        let value = self.builder.build_load(self.context.i64_type(), slot, "")?;

        Ok(memory.read(self.context, value)?.into_int_value())
    }

    pub(super) fn index(
        &mut self,
        list: &'body Expression,
        index: &'body Expression,
        kind: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (list, lent) = self.lend(list)?;
        let value = self.element_at(list, lent, index, kind)?;
        self.retain(value)?;
        self.let_go(list, lent)?;

        Ok(value)
    }

    /// The element of the list at the index, which the list still holds.
    pub(super) fn element_at(
        &mut self,
        list: BasicValueEnum<'context>,
        lent: bool,
        index: &'body Expression,
        kind: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let mark = self.kept.len();
        if !lent {
            self.keep(list);
        }
        let index = self.value(index)?.into_int_value();
        let (start, length) = self.elements(list.into_pointer_value())?;
        self.within(index, length)?;
        self.kept.truncate(mark);
        let held = value_type(self.context, kind);
        // SAFETY: the index is one the list has.
        let slot = unsafe { self.builder.build_in_bounds_gep(held, start, &[index], "")? };

        self.load_element(held, slot)
    }

    /// The element at the slot, whose fields are read one by one.
    pub(super) fn load_element(
        &self,
        held: BasicTypeEnum<'context>,
        slot: PointerValue<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let Some(fields) = fields_of(held) else {
            return Memory::Element(held).read(self.context, self.builder.build_load(held, slot, "")?);
        };
        let mut value = held.into_struct_type().get_undef();
        for (index, kind) in fields.get_field_types_iter().enumerate() {
            let place = u32::try_from(index).map_err(|_| Failure::new("a class has too many fields"))?;
            let slot = self.builder.build_struct_gep(fields, slot, place, "")?;
            let field = Memory::Element(kind).read(self.context, self.builder.build_load(kind, slot, "")?)?;
            value = self.with_field(value, index, field)?;
        }

        Ok(value.into())
    }

    /// Writes the element, which becomes a holder of the value, over what the slot held before.
    fn store_element(&self, slot: PointerValue<'context>, value: BasicValueEnum<'context>) -> Result<(), Failure> {
        let Some(fields) = fields_of(value.get_type()) else {
            return Memory::Element(value.get_type()).tag(self.context, self.builder.build_store(slot, value)?);
        };
        let value = self.builder.build_extract_value(value.into_struct_value(), 0, "")?.into_struct_value();
        for index in 0..fields.count_fields() {
            let field = self.builder.build_extract_value(value, index, "")?;
            let slot = self.builder.build_struct_gep(fields, slot, index, "")?;
            Memory::Element(field.get_type()).tag(self.context, self.builder.build_store(slot, field)?)?;
        }

        Ok(())
    }

    /// The slot of the `List` at `index`, in the `List` at `outer`, which no other holder reads from then on.
    pub(super) fn element_slot(
        &mut self,
        outer: &'body Place,
        index: IntValue<'context>,
    ) -> Result<(Option<BasicValueEnum<'context>>, PointerValue<'context>), Failure> {
        let (object, slot) = self.place(outer)?;
        let mark = self.kept.len();
        if let Some(object) = object {
            self.keep(object);
        }
        let list = self.changing(slot, held_by(Element::Counted), false, self.is_owned(outer))?;
        let (start, length) = self.elements(list)?;
        self.within(index, length)?;
        self.kept.truncate(mark);
        let pointer = self.context.ptr_type(AddressSpace::default());

        // SAFETY: the index is one the list has.
        Ok((object, unsafe { self.builder.build_in_bounds_gep(pointer, start, &[index], "")? }))
    }

    pub(super) fn set_element(
        &mut self,
        place: &'body Place,
        index: &'body Expression,
        value: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (object, slot) = self.place(place)?;
        let mark = self.kept.len();
        if let Some(object) = object {
            self.keep(object);
        }
        let index = self.value(index)?.into_int_value();
        let value = self.value(value)?;
        self.keep(value);
        // The value may have grown the list, so the slot is read after it.
        let pointer = self.context.ptr_type(AddressSpace::default());
        let list = self.builder.build_load(pointer, slot, "")?.into_pointer_value();
        let (_, length) = self.elements(list)?;
        self.within(index, length)?;
        self.kept.truncate(mark);
        let list = self.changing(slot, held_as(value), false, self.is_owned(place))?;
        let (start, _) = self.elements(list)?;
        // SAFETY: the index is one the list has.
        let element = unsafe { self.builder.build_in_bounds_gep(value.get_type(), start, &[index], "")? };
        // The list holds the value, and so does what reads the assignment.
        self.retain(value)?;
        if held_as(value).is_flat {
            self.store_element(element, value)?;
        } else {
            self.store_as(Memory::Element(value.get_type()), element, value)?;
        }
        if let Some(object) = object {
            self.release(object)?;
        }

        Ok(value)
    }

    pub(super) fn append(&mut self, place: &'body Place, value: &'body Expression) -> Result<(), Failure> {
        let (object, slot) = self.place(place)?;
        let mark = self.kept.len();
        if let Some(object) = object {
            self.keep(object);
        }
        // The value is worked out first, so the list copies itself when the value holds it.
        let value = self.value(value)?;
        self.kept.truncate(mark);
        let list = self.changing(slot, held_as(value), true, self.is_owned(place))?;
        let (start, length) = self.elements(list)?;
        // SAFETY: the list has room for one more element.
        let element = unsafe { self.builder.build_in_bounds_gep(value.get_type(), start, &[length], "")? };
        self.store_element(element, value)?;
        let longer = self.builder.build_int_nuw_add(length, length.get_type().const_int(1, false), "")?;
        let slot = self.builder.build_struct_gep(layouts::list(self.context), list, LENGTH, "")?;
        Memory::Length.tag(self.context, self.builder.build_store(slot, longer)?)?;
        if let Some(object) = object {
            self.release(object)?;
        }

        Ok(())
    }

    /// Gives a list the loop writes the elements of one holder before its first turn, so no turn asks.
    pub(super) fn own(&mut self, local: Local, element: Element) -> Result<(), Failure> {
        let slot = self.locals[local.0];
        let list = self.builder.build_load(self.context.ptr_type(AddressSpace::default()), slot, "")?;
        let missing = self.builder.build_is_null(list.into_pointer_value(), "")?;
        let (held, after) = (self.block("held"), self.block("after"));
        self.builder.build_conditional_branch(missing, after, held)?;
        self.builder.position_at_end(held);
        self.changing(slot, held_by(element), false, false)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        self.owned.push(local);

        Ok(())
    }

    /// Gives each list a loop adds to on every turn the room for all of it, so it neither moves nor keeps room it never
    /// fills.
    pub(super) fn make_room(&self, growth: &borrow::Growth) -> Result<(), Failure> {
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let index = self.load(growth.index.0)?.into_int_value();
        let end = match &growth.end {
            Expression::Int(end) => integer.const_int(end.cast_unsigned(), true),
            Expression::Count(list) => {
                let Expression::Local(list) = **list else {
                    return Ok(());
                };
                let list = self.load(list.0)?.into_pointer_value();

                self.part(list, LENGTH, Memory::Length)?
            }
            Expression::Local(end) => self.load(end.0)?.into_int_value(),
            _ => return Ok(()),
        };
        let turns = self.builder.build_int_sub(end, index, "")?;
        let one = integer.const_int(u64::from(growth.through), false);
        let turns = self.builder.build_int_add(turns, one, "")?;
        for (list, times) in &growth.lists {
            let Some(Type::List(element)) = self.types.get(list.0).copied() else {
                continue;
            };
            let count = self.builder.build_int_mul(turns, integer.const_int(*times, false), "")?;
            let name = format!("sharp_list_expect_{}", name_of(element));
            let signature = self.context.void_type().fn_type(&[pointer.into(), integer.into()], false);
            let function =
                self.module.get_function(&name).unwrap_or_else(|| self.module.add_function(&name, signature, None));
            let held = self.load(list.0)?;
            self.builder.build_call(function, &[held.into(), count.into()], "")?;
        }

        Ok(())
    }

    /// Whether the first word of an object says that it has one holder.
    pub(super) fn is_alone(&self, word: IntValue<'context>) -> Result<IntValue<'context>, Failure> {
        let holder = word.get_type().const_int(HOLDER, false);
        let others = self.builder.build_int_sub(word, holder, "")?;

        Ok(self.builder.build_int_compare(IntPredicate::ULT, others, holder, "")?)
    }

    /// Whether the loop around the statement took care that the list has one holder.
    fn is_owned(&self, place: &Place) -> bool {
        matches!(place, Place::Local(local) if self.owned.contains(local))
    }

    /// The list in the slot, once it has one holder, and `room` for one more element. `owned` says it has one holder.
    fn changing(
        &self,
        slot: PointerValue<'context>,
        element: Held,
        room: bool,
        owned: bool,
    ) -> Result<PointerValue<'context>, Failure> {
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let list = self.builder.build_load(pointer, slot, "")?.into_pointer_value();
        let mut fits = Vec::new();
        if !owned {
            let holders = self.builder.build_load(integer, list, "")?.into_int_value();
            if let Some(load) = holders.as_instruction_value() {
                Memory::Holders.tag(self.context, load)?;
                if self.shared {
                    load.set_atomic_ordering(AtomicOrdering::Monotonic)
                        .map_err(|_| Failure::new("a load takes no ordering"))?;
                }
            }
            fits.push(self.is_alone(holders)?);
        }
        if room {
            let length = self.part(list, LENGTH, Memory::Length)?;
            let capacity = self.part(list, CAPACITY, Memory::Capacity)?;
            fits.push(self.builder.build_int_compare(IntPredicate::NE, length, capacity, "")?);
        }
        let Some(fits) = fits.into_iter().reduce(|one, other| self.builder.build_and(one, other, "").unwrap_or(other))
        else {
            return Ok(list);
        };
        let before = self.current()?;
        let (moves, goes_on) = (self.block("moves"), self.block("goes_on"));
        self.builder.build_conditional_branch(fits, goes_on, moves)?;
        self.builder.position_at_end(moves);
        let name = format!("sharp_list_{}_{}", if room { "grow" } else { "own" }, element.name);
        let function = self
            .module
            .get_function(&name)
            .unwrap_or_else(|| self.module.add_function(&name, pointer.fn_type(&[pointer.into()], false), None));
        let own = self.called(function, &[list.into()])?;
        self.builder.build_store(slot, own)?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);
        let held = self.builder.build_phi(pointer, "")?;
        held.add_incoming(&[(&list, before), (&own, moves)]);

        Ok(held.as_basic_value().into_pointer_value())
    }
}

/// How the runtime names the lists of an element, and whether each is its fields.
#[derive(Clone, Copy)]
struct Held {
    name: &'static str,
    is_flat: bool,
}

fn held_by(element: Element) -> Held {
    Held { name: name_of(element), is_flat: matches!(element, Element::Flat(_)) }
}

/// How a list holds the value.
fn held_as(value: BasicValueEnum<'_>) -> Held {
    if let Some(fields) = fields_of(value.get_type()) {
        return Held { name: flat_name(words(fields)), is_flat: true };
    }

    held_by(match value {
        _ if is_mixed(value) => Element::Mixed,
        BasicValueEnum::PointerValue(_) => Element::Counted,
        BasicValueEnum::IntValue(number) if number.get_type().get_bit_width() == 1 => Element::Byte,
        _ => Element::Word,
    })
}

/// The fields of the type of a [`Type::Struct`], the one struct that holds a struct alone.
fn fields_of(kind: BasicTypeEnum<'_>) -> Option<StructType<'_>> {
    let BasicTypeEnum::StructType(outer) = kind else {
        return None;
    };

    match outer.get_field_types().as_slice() {
        [BasicTypeEnum::StructType(fields)] => Some(*fields),
        _ => None,
    }
}

/// How many words of 8 bytes the fields take, as [`crate::mir::Flat::words`] counts them.
fn words(fields: StructType<'_>) -> usize {
    let mut end = 0usize;
    for kind in fields.get_field_types_iter() {
        end = match kind {
            BasicTypeEnum::IntType(kind) if kind.get_bit_width() == 1 => end + 1,
            _ => end.next_multiple_of(8) + 8,
        };
    }

    end.div_ceil(8)
}
