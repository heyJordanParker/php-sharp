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
use super::memory;
use super::value_type;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Flat;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Type;
use crate::mir::Width;
use crate::range::Range;
use crate::walk::Node;
use crate::walk::each;

/// Where [`layouts::list`] holds each part of a list.
const START: u32 = 2;
const LENGTH: u32 = 3;
const CAPACITY: u32 = 4;

/// What the runtime names each [`Element`] in its functions.
pub(super) fn name_of(element: Element) -> &'static str {
    match element {
        Element::Word | Element::Maybe => "words",
        Element::Byte => "bytes",
        Element::Counted => "references",
        Element::Mixed => "mixed",
        Element::Flat(_) => "fields",
        Element::Small(Width::Byte) => "small",
        Element::Small(Width::Half) => "halves",
    }
}

/// One holder in an object's first word, as sharp/runtime counts those beside the first, above what its cycle collector
/// keeps. A new object's word is 0.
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
        if let Some(kept) = self.kept_list(list) {
            let value = self.element_of(kept, index, kind)?;
            self.retain(value)?;

            return Ok(value);
        }
        let (list, lent) = if self.is_quiet(index) { self.glance(list)? } else { self.lend(list)? };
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
        let is_checked = matches!(index, Expression::Within(..));
        let from_start = self.ranges.is_from_start(index);
        let index = self.value(index)?.into_int_value();
        let (start, length) = self.elements(list.into_pointer_value())?;
        if !is_checked {
            self.within(index, length, from_start)?;
        }
        self.kept.truncate(mark);
        let held = value_type(self.context, kind);
        // SAFETY: the index is one the list has.
        let slot = unsafe { self.place_at(held, start, index)? };
        let element = self.load_element_of(kind, slot)?;
        if self.presence.element(kind) {
            memory::present(self.context, element)?;
        }

        Ok(element)
    }

    /// Where the element at the index is, of a list whose elements start there.
    ///
    /// # Safety
    ///
    /// The list has the element, or room for it.
    pub(super) unsafe fn place_at(
        &self,
        kind: BasicTypeEnum<'context>,
        start: PointerValue<'context>,
        index: IntValue<'context>,
    ) -> Result<PointerValue<'context>, Failure> {
        let place = layouts::place(self.context, kind);

        // SAFETY: the caller's contract above.
        Ok(unsafe { self.builder.build_in_bounds_gep(place, start, &[index], "")? })
    }

    /// The element at the index of the list whose elements start there and are as many.
    pub(super) fn element_of(
        &mut self,
        (start, length): (PointerValue<'context>, IntValue<'context>),
        index: &'body Expression,
        kind: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let is_checked = matches!(index, Expression::Within(..));
        let from_start = self.ranges.is_from_start(index);
        let index = self.value(index)?.into_int_value();
        if !is_checked {
            self.within(index, length, from_start)?;
        }
        let held = value_type(self.context, kind);
        // SAFETY: the index is one the list has.
        let slot = unsafe { self.place_at(held, start, index)? };
        let element = self.load_element_of(kind, slot)?;
        if self.presence.element(kind) {
            memory::present(self.context, element)?;
        }

        Ok(element)
    }

    /// The index in the whole list of an element that a part of it has.
    pub(super) fn place_within(
        &mut self,
        index: &'body Expression,
        start: &'body Expression,
        count: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let index = self.value(index)?.into_int_value();
        let count = self.value(count)?.into_int_value();
        self.within(index, count, false)?;
        let start = self.value(start)?.into_int_value();

        Ok(self.builder.build_int_nuw_add(start, index, "")?.into())
    }

    /// The element at the slot, whose fields are read one by one.
    pub(super) fn load_element(
        &self,
        held: BasicTypeEnum<'context>,
        slot: PointerValue<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        if fields_of(held).is_none() {
            return Memory::Element(held).read(self.context, self.builder.build_load(held, slot, "")?);
        }

        self.load_parts(held, slot)
    }

    /// The element of the type at the slot, whose numbers are among those that the fields of its class hold.
    pub(super) fn load_element_of(
        &self,
        kind: Type,
        slot: PointerValue<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let held = value_type(self.context, kind);
        match kind {
            Type::Struct(flat) => self.load_fields(flat, held, slot),
            _ => self.load_element(held, slot),
        }
    }

    fn load_fields(
        &self,
        flat: Flat,
        held: BasicTypeEnum<'context>,
        slot: PointerValue<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let Some(parts) = fields_of(held) else {
            return self.load_element(held, slot);
        };
        let mut value = parts.get_undef();
        for (index, kind) in (0..).zip(parts.get_field_types_iter()) {
            let place = self.builder.build_struct_gep(parts, slot, index, "")?;
            let part = match flat.fields.get(index as usize) {
                Some(Type::Struct(inner)) => self.load_fields(*inner, kind, place)?,
                _ => self.load_parts(kind, place)?,
            };
            // All fields of no object are 0.
            memory::among(self.context, part, self.ranges.field(flat.class, index as usize).or(Range::of(0)))?;
            value = self.builder.build_insert_value(value, part, index, "")?.into_struct_value();
        }
        let whole = held.into_struct_type().get_undef();

        Ok(self.builder.build_insert_value(whole, value, 0, "")?.as_basic_value_enum())
    }

    fn load_parts(
        &self,
        kind: BasicTypeEnum<'context>,
        slot: PointerValue<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let BasicTypeEnum::StructType(parts) = kind else {
            return Memory::Element(kind).read(self.context, self.builder.build_load(kind, slot, "")?);
        };
        let mut value = parts.get_undef();
        for (index, kind) in (0..).zip(parts.get_field_types_iter()) {
            let part = self.load_parts(kind, self.builder.build_struct_gep(parts, slot, index, "")?)?;
            value = self.builder.build_insert_value(value, part, index, "")?.into_struct_value();
        }

        Ok(value.into())
    }

    /// Writes the element, which becomes a holder of the value, over what the slot held before.
    pub(super) fn store_element(
        &self,
        slot: PointerValue<'context>,
        value: BasicValueEnum<'context>,
    ) -> Result<(), Failure> {
        if fields_of(value.get_type()).is_none() {
            return Memory::Element(value.get_type()).tag(self.context, self.builder.build_store(slot, value)?);
        }

        self.store_parts(slot, value)
    }

    fn store_parts(&self, slot: PointerValue<'context>, value: BasicValueEnum<'context>) -> Result<(), Failure> {
        let BasicValueEnum::StructValue(parts) = value else {
            return Memory::Element(value.get_type()).tag(self.context, self.builder.build_store(slot, value)?);
        };
        for index in 0..parts.get_type().count_fields() {
            let part = self.builder.build_extract_value(parts, index, "")?;
            self.store_parts(self.builder.build_struct_gep(parts.get_type(), slot, index, "")?, part)?;
        }

        Ok(())
    }

    /// A list on the stack, of the `count` elements at `array`, which nothing lets go of.
    pub(super) fn stacked_list(
        &self,
        array: PointerValue<'context>,
        count: IntValue<'context>,
    ) -> Result<PointerValue<'context>, Failure> {
        let layout = layouts::list(self.context);
        let list = self.room(layout.into())?;
        let holders = self.context.i64_type().const_int(LASTING, false);
        Memory::Holders.tag(self.context, self.builder.build_store(list, holders)?)?;
        for (part, value, memory) in [
            (START, BasicValueEnum::from(array), Memory::Start),
            (LENGTH, count.into(), Memory::Length),
            (CAPACITY, self.builder.build_int_truncate(count, self.context.i32_type(), "")?.into(), Memory::Capacity),
        ] {
            let slot = self.builder.build_struct_gep(layout, list, part, "")?;
            memory.tag(self.context, self.builder.build_store(slot, value)?)?;
        }

        Ok(list)
    }

    /// Inserts the element into a list of the fields of objects, as the runtime does for one of references.
    pub(super) fn insert_fields(
        &self,
        slot: PointerValue<'context>,
        index: IntValue<'context>,
        value: BasicValueEnum<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let place = self.array(value.get_type(), &[value])?;
        let taken = [pointer.into(), index.get_type().into(), pointer.into()];
        let name = "sharp_list_put_in_fields";
        let signature = self.context.void_type().fn_type(&taken, false);
        let function =
            self.module.get_function(name).unwrap_or_else(|| self.module.add_function(name, signature, None));
        self.builder.build_call(function, &[slot.into(), index.into(), place.into()], "")?;

        Ok(self.context.bool_type().const_int(1, false).into())
    }

    /// Takes the element at an index the list has out of it, or puts `other` in its place, and gives the element. What
    /// reads that becomes its holder, and the list the holder of `other`.
    pub(super) fn take_out(
        &mut self,
        place: &Place,
        slot: PointerValue<'context>,
        index: IntValue<'context>,
        kind: BasicTypeEnum<'context>,
        other: Option<BasicValueEnum<'context>>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let held = held_as(kind.const_zero());
        let list = self.changing(slot, place, held, false)?;
        let (start, length) = self.elements(list)?;
        // SAFETY: the index is one the list has.
        let element = unsafe { self.place_at(kind, start, index)? };
        let value = self.load_element(kind, element)?;
        if let Some(other) = other {
            self.store_element(element, other)?;

            return Ok(value);
        }
        // The last one leaves with no call, and any other has the ones after it move.
        let shorter = self.builder.build_int_nuw_sub(length, length.get_type().const_int(1, false), "")?;
        let is_end = self.builder.build_int_compare(IntPredicate::EQ, index, shorter, "")?;
        let (shrinks, moves, after) = (self.block("shrinks"), self.block("moves"), self.block("after"));
        self.builder.build_conditional_branch(is_end, shrinks, moves)?;
        self.builder.position_at_end(shrinks);
        let slot = self.builder.build_struct_gep(layouts::list(self.context), list, LENGTH, "")?;
        Memory::Length.tag(self.context, self.builder.build_store(slot, shorter)?)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(moves);
        let name = format!("sharp_list_take_out_{}", held.name);
        let signature = self.context.void_type().fn_type(&[pointer.into(), index.get_type().into()], false);
        let function =
            self.module.get_function(&name).unwrap_or_else(|| self.module.add_function(&name, signature, None));
        self.builder.build_call(function, &[list.into(), index.into()], "")?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);

        Ok(value)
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
        let list = self.changing(slot, outer, held_by(Element::Counted), false)?;
        let (start, length) = self.elements(list)?;
        self.within(index, length, false)?;
        self.kept.truncate(mark);
        let pointer = self.context.ptr_type(AddressSpace::default());

        // SAFETY: the index is one the list has.
        Ok((object, unsafe { self.builder.build_in_bounds_gep(pointer, start, &[index], "")? }))
    }

    /// Writes the element, and gives the value with a holder of its own where the code `reads` it.
    pub(super) fn set_element(
        &mut self,
        place: &'body Place,
        index: &'body Expression,
        value: &'body Expression,
        reads: bool,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (object, slot) = self.place(place)?;
        let mark = self.kept.len();
        if let Some(object) = object {
            self.keep(object);
        }
        let at = index;
        let index = self.value(index)?.into_int_value();
        let is_first = |first: &Expression| {
            matches!(first, Expression::Index(list, of, Type::Text)
                if is_read_of(place, list) && is_same_again(at, of))
        };
        if let Some(grown) = self.grown(value, &is_first)? {
            let pointer = self.context.ptr_type(AddressSpace::default());
            let list = self.list_in(slot, place)?;
            let (_, length) = self.elements(list)?;
            self.within(index, length, self.ranges.is_from_start(at))?;
            self.kept.truncate(mark);
            let list = self.changing(slot, place, held_by(Element::Counted), false)?;
            let (start, _) = self.elements(list)?;
            // SAFETY: the index is one the list has.
            let element = unsafe { self.builder.build_in_bounds_gep(pointer, start, &[index], "")? };
            let longer = self.grow(element, Some(Memory::Element(pointer.into())), &grown)?;
            self.grew(grown)?;
            if reads {
                self.retain(longer)?;
            }
            if let Some(object) = object {
                self.release(object)?;
            }

            return Ok(longer);
        }
        let value = self.value(value)?;
        self.keep(value);
        // The value may have grown the list, so the slot is read after it.
        let list = self.list_in(slot, place)?;
        let (_, length) = self.elements(list)?;
        self.within(index, length, self.ranges.is_from_start(at))?;
        self.kept.truncate(mark);
        let list = self.changing(slot, place, held_as(value), false)?;
        let (start, _) = self.elements(list)?;
        // SAFETY: the index is one the list has.
        let element = unsafe { self.place_at(value.get_type(), start, index)? };
        // The list holds the value, and so does what reads the assignment.
        if reads {
            self.retain(value)?;
        }
        if held_as(value).is_flat {
            let before = self.load_element(value.get_type(), element)?;
            self.store_element(element, value)?;
            self.release(before)?;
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
        let list = self.growing(place, slot, held_as(value))?;
        let (start, length) = self.elements(list)?;
        // SAFETY: the list has room for one more element.
        let element = unsafe { self.place_at(value.get_type(), start, length)? };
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
        self.changing(slot, &Place::Local(local), held_by(element), false)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        self.owned.push(local);

        Ok(())
    }

    /// Gives each list a loop adds to on every turn the room for all of it, so it neither moves nor keeps room it never
    /// fills. No turn asks again whether one has it that `alone` says stays without another holder.
    pub(super) fn make_room(
        &mut self,
        growth: &borrow::Growth<'body>,
        alone: &dyn Fn(&Local) -> bool,
    ) -> Result<(), Failure> {
        if !self.is_quiet(growth.end) {
            return Ok(());
        }
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let index = self.load(growth.index.0)?.into_int_value();
        let end = self.value(growth.end)?.into_int_value();
        let turns = self.builder.build_int_sub(end, index, "")?;
        let one = integer.const_int(u64::from(growth.through), false);
        let turns = self.builder.build_int_add(turns, one, "")?;
        // No list has room for more, and the product of fewer fits in a word.
        let most = integer.const_int(super::memory::LONGEST, false);
        let counts = self.builder.build_int_compare(IntPredicate::ULT, turns, most, "")?;
        let turns = self.builder.build_select(counts, turns, integer.const_zero(), "")?.into_int_value();
        for (list, times) in &growth.lists {
            let Some(Type::List(element)) = self.types.get(list.0).copied() else {
                continue;
            };
            let count = self.builder.build_int_mul(turns, integer.const_int(*times, false), "")?;
            let held = self.load(list.0)?.into_pointer_value();
            // A list that holds nothing yet gives its place to one of its own with the room.
            let empty = self.empty_list(element);
            let is_empty = self.builder.build_int_compare(IntPredicate::EQ, held, empty, "")?;
            let adds = self.builder.build_int_compare(IntPredicate::NE, count, integer.const_zero(), "")?;
            let begins = self.builder.build_and(is_empty, adds, "")?;
            let (new, old, after) = (self.block("new"), self.block("old"), self.block("after"));
            self.builder.build_conditional_branch(begins, new, old)?;
            self.builder.position_at_end(new);
            let roomy = self.roomy_list(element, count)?;
            let is_enough = self.has_room(roomy, integer.const_zero(), count)?;
            let from_new = self.current()?;
            self.builder.build_unconditional_branch(after)?;
            self.builder.position_at_end(old);
            let is_ready = self.is_ready(held, empty, count)?;
            let from_old = self.current()?;
            let asks = self.block("asks");
            self.builder.build_conditional_branch(is_ready, after, asks)?;
            self.builder.position_at_end(asks);
            let signature = pointer.fn_type(&[pointer.into(), integer.into()], false);
            let function = self.runtime_function(&format!("sharp_list_expect_{}", name_of(element)), signature);
            let made = self.called(function, &[held.into(), count.into()])?.into_pointer_value();
            let is_made = self.is_ready(made, empty, count)?;
            let from_asked = self.current()?;
            self.builder.build_unconditional_branch(after)?;
            self.builder.position_at_end(after);
            let own = self.builder.build_phi(pointer, "")?;
            own.add_incoming(&[(&roomy, from_new), (&held, from_old), (&made, from_asked)]);
            let has_room = self.builder.build_phi(self.context.bool_type(), "")?;
            has_room.add_incoming(&[(&is_enough, from_new), (&is_ready, from_old), (&is_made, from_asked)]);
            let has_room = has_room.as_basic_value().into_int_value();
            self.builder.build_store(self.locals[list.0], own.as_basic_value())?;
            if alone(list) {
                self.roomy.push((*list, has_room));
            }
        }

        Ok(())
    }

    /// Whether the list has one holder and room for `count` more elements. A local that was given nothing yet holds none,
    /// which `empty` stands for.
    fn is_ready(
        &self,
        list: PointerValue<'context>,
        empty: PointerValue<'context>,
        count: IntValue<'context>,
    ) -> Result<IntValue<'context>, Failure> {
        let is_none = self.builder.build_is_null(list, "")?;
        let list = self.builder.build_select(is_none, empty, list, "")?.into_pointer_value();
        let is_alone = self.is_alone(self.holders(list)?)?;
        let length = self.part(list, LENGTH, Memory::Length)?;
        let has_room = self.has_room(list, length, count)?;

        Ok(self.builder.build_and(is_alone, has_room, "")?)
    }

    /// Whether the list of `length` elements has room for `count` more.
    fn has_room(
        &self,
        list: PointerValue<'context>,
        length: IntValue<'context>,
        count: IntValue<'context>,
    ) -> Result<IntValue<'context>, Failure> {
        let slot = self.builder.build_struct_gep(layouts::list(self.context), list, CAPACITY, "")?;
        let capacity = self.builder.build_load(self.context.i32_type(), slot, "")?;
        let capacity = Memory::Capacity.read(self.context, capacity)?.into_int_value();
        let capacity = self.builder.build_int_z_extend(capacity, count.get_type(), "")?;
        let room = self.builder.build_int_nuw_sub(capacity, length, "")?;

        Ok(self.builder.build_int_compare(IntPredicate::UGE, room, count, "")?)
    }

    /// A list of the program's own with no elements and room for `count` of them.
    fn roomy_list(&self, element: Element, count: IntValue<'context>) -> Result<PointerValue<'context>, Failure> {
        let (pointer, small, bool) =
            (self.context.ptr_type(AddressSpace::default()), self.context.i32_type(), self.context.bool_type());
        let name = format!("sharp_list_roomy_{}", name_of(element));
        let list = if let Element::Flat(flat) = element {
            let (words, counted) = flat.words();
            let signature = pointer.fn_type(&[count.get_type().into(), small.into(), small.into(), bool.into()], false);
            let shape = [small.const_int(words as u64, false), small.const_int(counted.into(), false)];
            let leads = bool.const_int(flat.leads().into(), false);
            let taken = [count.into(), shape[0].into(), shape[1].into(), leads.into()];

            self.called(self.runtime_function(&name, signature), &taken)?
        } else {
            let signature = pointer.fn_type(&[count.get_type().into()], false);

            self.called(self.runtime_function(&name, signature), &[count.into()])?
        };

        Ok(list.into_pointer_value())
    }

    /// The first word of an object, which says how many hold it.
    fn holders(&self, object: PointerValue<'context>) -> Result<IntValue<'context>, Failure> {
        let holders = self.builder.build_load(self.context.i64_type(), object, "")?.into_int_value();
        if let Some(load) = holders.as_instruction_value() {
            Memory::Holders.tag(self.context, load)?;
            if self.shared {
                load.set_atomic_ordering(AtomicOrdering::Monotonic)
                    .map_err(|_| Failure::new("a load takes no ordering"))?;
            }
        }

        Ok(holders)
    }

    /// Whether the first word of an object says that it has one holder.
    pub(super) fn is_alone(&self, word: IntValue<'context>) -> Result<IntValue<'context>, Failure> {
        let holder = word.get_type().const_int(HOLDER, false);

        Ok(self.builder.build_int_compare(IntPredicate::ULT, word, holder, "")?)
    }

    /// Whether the list has one holder, always or as the loop around the statement took care of.
    pub(super) fn is_owned(&self, place: &Place) -> bool {
        matches!(place, Place::Local(local) if self.owned.contains(local)) || self.lists.holds(place, &self.alone)
    }

    /// The list in the slot of the place, once it has one holder and room for one more element.
    fn growing(
        &self,
        place: &Place,
        slot: PointerValue<'context>,
        element: Held,
    ) -> Result<PointerValue<'context>, Failure> {
        let known = self.roomy.iter().rev().find(|(list, _)| matches!(place, Place::Local(local) if local == list));
        let Some((_, has_room)) = known else {
            return self.changing(slot, place, element, true);
        };
        let pointer = self.context.ptr_type(AddressSpace::default());
        let list = self.list_in(slot, place)?;
        let before = self.current()?;
        let (asks, goes_on) = (self.block("asks"), self.block("goes_on"));
        self.builder.build_conditional_branch(*has_room, goes_on, asks)?;
        self.builder.position_at_end(asks);
        let own = self.changing(slot, place, element, true)?;
        let asked = self.current()?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);
        let held = self.builder.build_phi(pointer, "")?;
        held.add_incoming(&[(&list, before), (&own, asked)]);

        Ok(held.as_basic_value().into_pointer_value())
    }

    /// What the memory of the place holds, which is a list.
    fn memory_of(&self, place: &Place) -> Memory<'context> {
        let pointer = self.context.ptr_type(AddressSpace::default()).into();
        match place {
            Place::Local(_) => Memory::Held,
            Place::Field(_, _, index) => Memory::Field(*index, pointer),
            Place::Element(..) => Memory::Element(pointer),
        }
    }

    /// The list in the slot of the place.
    pub(super) fn list_in(
        &self,
        slot: PointerValue<'context>,
        place: &Place,
    ) -> Result<PointerValue<'context>, Failure> {
        let list = self.builder.build_load(self.context.ptr_type(AddressSpace::default()), slot, "")?;

        Ok(self.memory_of(place).read(self.context, list)?.into_pointer_value())
    }

    /// The list in the slot of the place, once it has one holder, and `room` for one more element.
    pub(super) fn changing(
        &self,
        slot: PointerValue<'context>,
        place: &Place,
        element: Held,
        room: bool,
    ) -> Result<PointerValue<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let list = self.list_in(slot, place)?;
        let mut fits = Vec::new();
        if !self.is_owned(place) {
            fits.push(self.is_alone(self.holders(list)?)?);
        }
        if room {
            let length = self.part(list, LENGTH, Memory::Length)?;
            let half = self.context.i32_type();
            let slot = self.builder.build_struct_gep(layouts::list(self.context), list, CAPACITY, "")?;
            let capacity = self.builder.build_load(half, slot, "")?;
            let capacity = Memory::Capacity.read(self.context, capacity)?.into_int_value();
            // No list has room for more elements than a half counts.
            let length = self.builder.build_int_truncate(length, half, "")?;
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
        self.memory_of(place).tag(self.context, self.builder.build_store(slot, own)?)?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);
        let held = self.builder.build_phi(pointer, "")?;
        held.add_incoming(&[(&list, before), (&own, moves)]);

        Ok(held.as_basic_value().into_pointer_value())
    }
}

/// Whether the expression reads what the place holds, once the place is worked out.
fn is_read_of(place: &Place, read: &Expression) -> bool {
    match (place, read) {
        (place, Expression::At(_, read)) => is_read_of(place, read),
        (Place::Local(local), Expression::Local(read)) => local == read,
        (Place::Field(object, class, index), Expression::Field(of, from, at)) => {
            (class, index) == (from, at) && is_same_again(object, of)
        }
        (Place::Element(outer, index), Expression::Index(list, at, _)) => {
            is_read_of(outer, list) && is_same_again(index, at)
        }
        _ => false,
    }
}

/// Whether the second expression gives what the first gave, where nothing runs between them: the same number or local, the
/// local the first one set, or what the same operator works out from such.
fn is_same_again(first: &Expression, second: &Expression) -> bool {
    match (first, second) {
        (Expression::At(_, first), second) => is_same_again(first, second),
        (first, Expression::At(_, second)) => is_same_again(first, second),
        (Expression::Assign(set, _), Expression::Local(read)) => set == read,
        (Expression::Assign(set, first), second) => !names(second, *set) && is_same_again(first, second),
        (Expression::Local(first), Expression::Local(second)) => first == second,
        (Expression::Int(first), Expression::Int(second)) => first == second,
        (Expression::Binary(of, kind, left, right), Expression::Binary(other, same, first, second)) => {
            (of, kind) == (other, same) && is_same_again(left, first) && is_same_again(right, second)
        }
        _ => false,
    }
}

fn names(expression: &Expression, local: Local) -> bool {
    let mut names = false;
    each(expression, &mut |node| names |= matches!(node, Node::Expression(Expression::Local(read)) if *read == local));

    names
}

/// How the runtime names the lists of an element, and whether each is its fields.
#[derive(Clone, Copy)]
pub(super) struct Held {
    name: &'static str,
    is_flat: bool,
}

fn held_by(element: Element) -> Held {
    Held { name: name_of(element), is_flat: matches!(element, Element::Flat(_)) }
}

/// How a list holds the value.
pub(super) fn held_as(value: BasicValueEnum<'_>) -> Held {
    if fields_of(value.get_type()).is_some() {
        return Held { name: "fields", is_flat: true };
    }

    held_by(match value {
        _ if is_mixed(value) => Element::Mixed,
        BasicValueEnum::PointerValue(_) => Element::Counted,
        BasicValueEnum::IntValue(number) => match number.get_type().get_bit_width() {
            1 => Element::Byte,
            8 => Element::Small(Width::Byte),
            32 => Element::Small(Width::Half),
            _ => Element::Word,
        },
        _ => Element::Word,
    })
}

/// The fields of the type of a [`Type::Struct`], the one struct that holds a struct alone.
pub(super) fn fields_of(kind: BasicTypeEnum<'_>) -> Option<StructType<'_>> {
    let BasicTypeEnum::StructType(outer) = kind else {
        return None;
    };

    match outer.get_field_types().as_slice() {
        [BasicTypeEnum::StructType(fields)] => Some(*fields),
        _ => None,
    }
}
