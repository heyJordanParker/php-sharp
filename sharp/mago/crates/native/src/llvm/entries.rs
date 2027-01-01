//! The entries of a `Map` or a `Set`, which compiled code reads and writes where they lie.

use inkwell::AddressSpace;
use inkwell::IntPredicate;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValueEnum;
use inkwell::values::IntValue;
use inkwell::values::PointerValue;

use super::Failure;
use super::Writer;
use super::layouts;
use super::packed::PackedKey;
use super::value_type;
use crate::mir::Expression;
use crate::mir::Pack;
use crate::mir::Place;
use crate::mir::Type;
use crate::walk::Node;
use crate::walk::each;

/// Where [`layouts::keyed`] holds the entries and their number, the removed ones included.
pub(super) const LISTED: u32 = 3;
pub(super) const PLACES: u32 = 4;

/// Where [`layouts::entry`] holds each part.
const VALUE: u32 = 0;
const WORD: u32 = 1;
const NEXT: u32 = 3;

/// The `next` of an entry that was removed.
pub(super) const GONE: u64 = u32::MAX as u64 - 1;

/// A key as the runtime looks it up.
#[derive(Clone, Copy)]
pub(super) enum Key<'context> {
    /// Its one word, and what the word is.
    Word(IntValue<'context>, IntValue<'context>),
    Packed(PackedKey<'context>),
}

/// The slot a write found its key in, which the read of the same key in what it writes takes.
#[derive(Clone, Copy)]
pub(super) struct Found<'context, 'body> {
    read: &'body Expression,
    slot: PointerValue<'context>,
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// How many places for entries the table has filled.
    pub(super) fn places(&mut self, table: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let (table, lent) = self.glance(table)?;
        let layout = layouts::keyed(self.context);
        let slot = self.builder.build_struct_gep(layout, table.into_pointer_value(), PLACES, "")?;
        let places = self.builder.build_load(self.context.i64_type(), slot, "")?;
        self.let_go(table, lent)?;

        Ok(places)
    }

    /// Whether the entry at the place was removed.
    pub(super) fn is_gone(
        &mut self,
        table: &'body Expression,
        place: &'body Expression,
        pack: Option<Pack>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (table, lent) = self.glance(table)?;
        if let Some(pack) = pack {
            let place = self.value(place)?.into_int_value();
            let gone = self.packed_is_gone(self.packed_at(table.into_pointer_value(), place, pack, None)?)?;
            self.let_go(table, lent)?;

            return Ok(gone.into());
        }
        let next = self.entry_part(table, place, NEXT)?;
        let next = self.builder.build_load(self.context.i32_type(), next, "")?.into_int_value();
        let gone = self.context.i32_type().const_int(GONE, false);
        let gone = self.builder.build_int_compare(IntPredicate::EQ, next, gone, "")?;
        self.let_go(table, lent)?;

        Ok(gone.into())
    }

    /// The key of the type at the place, or the value.
    pub(super) fn entry_at(
        &mut self,
        table: &'body Expression,
        place: &'body Expression,
        (kind, pack): (Type, Option<Pack>),
        key: bool,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (table, lent) = self.glance(table)?;
        let value = if let Some(pack) = pack {
            let place = self.value(place)?.into_int_value();
            let slot = self.packed_at(table.into_pointer_value(), place, pack, Some(key))?;
            self.load_element(value_type(self.context, kind), slot)?
        } else {
            let slot = self.entry_part(table, place, if key { WORD } else { VALUE })?;
            self.builder.build_load(value_type(self.context, kind), slot, "")?
        };
        self.retain(value)?;
        self.let_go(table, lent)?;

        Ok(value)
    }

    fn entry_part(
        &mut self,
        table: BasicValueEnum<'context>,
        place: &'body Expression,
        part: u32,
    ) -> Result<PointerValue<'context>, Failure> {
        let place = self.value(place)?.into_int_value();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let layout = layouts::keyed(self.context);
        let entries = self.builder.build_struct_gep(layout, table.into_pointer_value(), LISTED, "")?;
        let entries = self.builder.build_load(pointer, entries, "")?.into_pointer_value();
        let entry = layouts::entry(self.context);
        // SAFETY: the place is one the table has, as the loop that reads it counts them.
        let entry_at = unsafe { self.builder.build_in_bounds_gep(entry, entries, &[place], "")? };

        Ok(self.builder.build_struct_gep(entry, entry_at, part, "")?)
    }

    /// The slot of the key's value, or null.
    pub(super) fn found(
        &self,
        table: BasicValueEnum<'context>,
        key: Key<'context>,
        of: Type,
    ) -> Result<PointerValue<'context>, Failure> {
        let (word, kind) = match key {
            Key::Word(word, kind) => (word, kind),
            Key::Packed(key) => return self.packed_slot(table, key),
        };
        let pointer = self.context.ptr_type(AddressSpace::default());
        let integer = self.context.i64_type();
        let (name, key): (_, BasicMetadataValueEnum<'context>) = match of {
            Type::Int => ("sharp_table_find_int", word.into()),
            Type::Text => ("sharp_table_find_text", self.builder.build_int_to_ptr(word, pointer, "")?.into()),
            _ => {
                let arguments = [table.into(), word.into(), kind.into()];

                return Ok(self.called(self.runtime.tables.find, &arguments)?.into_pointer_value());
            }
        };
        let taken = if of == Type::Int { integer.into() } else { pointer.into() };
        let signature = pointer.fn_type(&[pointer.into(), taken], false);
        let find = self.module.get_function(name).unwrap_or_else(|| self.module.add_function(name, signature, None));

        Ok(self.called(find, &[table.into(), key])?.into_pointer_value())
    }

    /// The value of the key, or of the index of a list, which leaves null in its place where nobody else holds what it is
    /// in. What reads that becomes its holder.
    pub(super) fn take_value(
        &mut self,
        place: &'body Place,
        key: &'body Expression,
        kind: Option<Type>,
        of: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let (object, held) = self.place(place)?;
        let Some(kind) = kind else {
            let index = self.value(key)?.into_int_value();
            let list = self.builder.build_load(pointer, held, "")?.into_pointer_value();
            let (_, length) = self.elements(list)?;
            let mark = self.kept.len();
            if let Some(object) = object {
                self.keep(object);
            }
            self.within(index, length)?;
            self.kept.truncate(mark);
            let taken = self.element_taken(list, index, value_type(self.context, of).const_zero())?;
            if let Some(object) = object {
                self.release(object)?;
            }

            return Ok(taken);
        };
        let (key, lent) = self.glance(key)?;
        let table = self.builder.build_load(pointer, held, "")?;
        let slot = self.found(table, self.word(key, kind)?, kind)?;
        self.let_go(key, lent)?;
        let missing = self.builder.build_is_null(slot, "")?;
        let before = self.current()?;
        let (found, alone, counts, after) =
            (self.block("found"), self.block("takes"), self.block("counts"), self.block("after"));
        self.builder.build_conditional_branch(missing, after, found)?;
        self.builder.position_at_end(found);
        let held = value_type(self.context, of);
        let value = self.load_element(held, slot)?;
        let integer = self.context.i64_type();
        let holders = self.builder.build_load(integer, table.into_pointer_value(), "")?.into_int_value();
        self.builder.build_conditional_branch(self.is_alone(holders)?, alone, counts)?;
        self.builder.position_at_end(alone);
        self.store_element(slot, held.const_zero())?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(counts);
        self.retain(value)?;
        let counted = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let taken = self.builder.build_phi(held, "")?;
        taken.add_incoming(&[(&held.const_zero(), before), (&value, alone), (&value, counted)]);
        if let Some(object) = object {
            self.release(object)?;
        }

        Ok(taken.as_basic_value())
    }

    /// The element at an index the list has. A list that nobody else holds keeps `nothing` in its place.
    fn element_taken(
        &mut self,
        list: PointerValue<'context>,
        index: IntValue<'context>,
        nothing: BasicValueEnum<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let kind = nothing.get_type();
        let (start, _) = self.elements(list)?;
        // SAFETY: the index is one the list has.
        let element = unsafe { self.builder.build_in_bounds_gep(kind, start, &[index], "")? };
        let value = self.load_element(kind, element)?;
        let holders = self.builder.build_load(self.context.i64_type(), list, "")?.into_int_value();
        let (alone, counts, after) = (self.block("takes"), self.block("counts"), self.block("after"));
        self.builder.build_conditional_branch(self.is_alone(holders)?, alone, counts)?;
        self.builder.position_at_end(alone);
        self.store_element(element, nothing)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(counts);
        self.retain(value)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);

        Ok(value)
    }

    /// The slot that the read of the key found it in, where the write around it looked for the same key.
    pub(super) fn found_before(&self, read: &Expression) -> Option<PointerValue<'context>> {
        self.found.filter(|found| std::ptr::eq(found.read, read)).map(|found| found.slot)
    }

    /// Writes the value of a key the table has where it lies, for a write that reads the same key first, such as
    /// `counts[word] = (counts[word] ?? 0) + 1`. It gives none for any other write.
    pub(super) fn put_again(
        &mut self,
        place: &'body Place,
        key: &'body Expression,
        value: &'body Expression,
        kind: Type,
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let Some(read) = reads_same(place, key, value, kind) else {
            return Ok(None);
        };
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let Expression::Lookup(.., of) = read else {
            return Ok(None);
        };
        let mark = self.kept.len();
        let (object, table) = self.place(place)?;
        if let Some(object) = object {
            self.keep(object);
        }
        let (key, lent) = self.lend(key)?;
        if !lent {
            self.keep(key);
        }
        let held = self.builder.build_load(pointer, table, "")?;
        let word = self.word(key, kind)?;
        let slot = self.found(held, word, kind)?;
        // A text that grows is changed where it is, and any other value is worked out from what the slot holds.
        let is_first = |first: &Expression| reads_or_else(first, read).is_some();
        let grown = if *of == Type::Text { self.grown(value, &is_first)? } else { None };
        let written = if grown.is_some() {
            None
        } else {
            let before = self.found.replace(Found { read, slot });
            let written = self.value(value);
            self.found = before;
            Some(written?)
        };
        self.kept.truncate(mark);
        // The table holds the value, and so does what reads the assignment.
        if let Some(written) = written {
            self.retain(written)?;
        }

        // What reads the key can hand the table out only by its value, so it is the same table still.
        let holders = self.builder.build_load(integer, held.into_pointer_value(), "")?.into_int_value();
        let alone = self.is_alone(holders)?;
        let there = self.builder.build_is_not_null(slot, "")?;
        let stays = self.builder.build_and(alone, there, "")?;
        let (writes, adds, after) = (self.block("writes"), self.block("adds"), self.block("after"));
        self.builder.build_conditional_branch(stays, writes, adds)?;
        self.builder.position_at_end(writes);
        let replaced = match (written, &grown) {
            (Some(written), _) if of.is_counted() => {
                self.store(slot, written)?;
                written
            }
            (Some(written), _) => {
                self.builder.build_store(slot, written)?;
                written
            }
            (None, Some(grown)) => {
                let longer = self.grow(slot, None, grown)?;
                self.retain(longer)?;
                longer
            }
            (None, None) => return Err(Failure::new("a write of an entry has no value")),
        };
        self.let_go(key, lent)?;
        let replaced_end = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(adds);
        if lent {
            self.retain(key)?;
        }
        let added = match (written, &grown) {
            (None, Some(grown)) => {
                let text = self.read_slot(slot, Type::Text)?.into_pointer_value();
                let missing = self.builder.build_is_null(text, "")?;
                let other = grown_from(value, read).ok_or(Failure::new("a text that grows starts at none"))?;
                let other = self.literal(other);
                // Growing takes the holder of the one, and the other is let go of.
                self.retain(other.into())?;
                let first = self.builder.build_select(missing, other, text, "")?;
                let second = self.builder.build_select(missing, text, other, "")?;
                let longer = self.grow_from(first, grown)?;
                self.release(second)?;
                self.retain(longer)?;
                longer
            }
            (written, _) => written.ok_or(Failure::new("a write of an entry has no value"))?,
        };
        self.add_entry(table, (word, key), Some(added))?;
        let added_end = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let given = if grown.is_some() {
            let given = self.builder.build_phi(pointer, "")?;
            given.add_incoming(&[(&replaced, replaced_end), (&added, added_end)]);
            given.as_basic_value()
        } else {
            replaced
        };
        if let Some(grown) = grown {
            self.grew(grown)?;
        }
        if let Some(object) = object {
            self.release(object)?;
        }

        Ok(Some(given))
    }

    /// Adds or replaces the entry of the key in the table the slot holds, which takes both. It says whether it is new.
    pub(super) fn add_entry(
        &self,
        table: PointerValue<'context>,
        (key, held): (Key<'context>, BasicValueEnum<'context>),
        value: Option<BasicValueEnum<'context>>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (word, kind) = match key {
            Key::Word(word, kind) => (word, kind),
            Key::Packed(key) => return self.put_packed(table, (key, held), value),
        };
        let integer = self.context.i64_type();
        let nothing = integer.const_zero();
        // The runtime takes the value in two words.
        let words = match value {
            None => [nothing, nothing],
            Some(BasicValueEnum::PointerValue(object)) => {
                [self.builder.build_ptr_to_int(object, integer, "")?, nothing]
            }
            Some(BasicValueEnum::FloatValue(number)) => {
                [self.builder.build_bit_cast(number, integer, "")?.into_int_value(), nothing]
            }
            Some(BasicValueEnum::IntValue(number)) => [self.builder.build_int_z_extend(number, integer, "")?, nothing],
            Some(value) => {
                let slot = self.room(self.slot_type())?;
                self.builder.build_store(slot, self.slot_type().const_zero())?;
                self.builder.build_store(slot, value)?;
                let layout = self.context.struct_type(&[integer.into(), integer.into()], false);
                let second = self.builder.build_struct_gep(layout, slot, 1, "")?;

                [slot, second]
                    .map(|slot| self.builder.build_load(integer, slot, ""))
                    .into_iter()
                    .collect::<Result<Vec<_>, _>>()?
                    .try_into()
                    .map(|[first, second]: [BasicValueEnum<'context>; 2]| {
                        [first.into_int_value(), second.into_int_value()]
                    })
                    .map_err(|_| Failure::new("a value has other than two words"))?
            }
        };
        let arguments = [table.into(), word.into(), kind.into(), words[0].into(), words[1].into()];

        self.called(self.runtime.tables.put, &arguments)
    }
}

/// The bytes a text starts with where the table has no entry of the key, of a write that adds to what `read` gives.
fn grown_from<'body>(value: &'body Expression, read: &Expression) -> Option<&'body [u8]> {
    match value {
        Expression::At(_, value) => grown_from(value, read),
        Expression::Join(parts) => parts.first().and_then(|first| grown_from(first, read)),
        first => reads_or_else(first, read),
    }
}

/// The text the expression gives where `read` gives null, of one that gives what `read` does or else that text.
fn reads_or_else<'body>(first: &'body Expression, read: &Expression) -> Option<&'body [u8]> {
    let Expression::Conditional(none, other, given) = first else {
        return None;
    };
    let Expression::IsNull(assigned) = bare(none) else {
        return None;
    };
    let Expression::Assign(held, found) = bare(assigned) else {
        return None;
    };
    let Expression::Text(other) = bare(other) else {
        return None;
    };

    (std::ptr::eq(bare(found), read) && *bare(given) == Expression::Local(*held)).then_some(other)
}

fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}

/// The one read of `key` in the table at the place in what the write of the same key writes, where nothing else in it
/// can change the table or the key.
fn reads_same<'body>(
    place: &Place,
    key: &Expression,
    value: &'body Expression,
    kind: Type,
) -> Option<&'body Expression> {
    let is_table = |from: &Expression| match (place, bare(from)) {
        (Place::Local(table), Expression::Local(from)) => table == from,
        (Place::Field(object, class, index), Expression::Field(of, from, at)) => {
            matches!(bare(object), Expression::Local(_)) && bare(object) == bare(of) && (class, index) == (from, at)
        }
        _ => false,
    };
    let key = bare(key);
    if !matches!(kind, Type::Int | Type::Text | Type::Packed(_))
        || !matches!(key, Expression::Local(_) | Expression::Int(_) | Expression::Text(_))
    {
        return None;
    }
    let mut found = Vec::new();
    let mut plain = true;
    each(value, &mut |node| {
        let Node::Expression(expression) = node else {
            plain = false;
            return;
        };
        match expression {
            Expression::Lookup(from, at, _, of) => {
                let same = is_table(from) && bare(at) == key;
                plain &= same && *of != Type::Mixed;
                found.push(expression);
            }
            Expression::Assign(local, _) => {
                plain &= *place != Place::Local(*local) && *key != Expression::Local(*local)
            }
            Expression::Local(_)
            | Expression::Int(_)
            | Expression::Float(_)
            | Expression::Bool(_)
            | Expression::Text(_)
            | Expression::Null(_)
            | Expression::At(..)
            | Expression::Binary(..)
            | Expression::Unary(..)
            | Expression::Conditional(..)
            | Expression::And(..)
            | Expression::Or(..)
            | Expression::Then(..)
            | Expression::IsNull(_)
            | Expression::Some(_)
            | Expression::Unwrap(_)
            | Expression::IntToFloat(_)
            | Expression::Join(_)
            | Expression::IntToText(_)
            | Expression::Field(..) => {}
            _ => plain = false,
        }
    });
    let [read] = found[..] else {
        return None;
    };

    plain.then_some(read)
}
