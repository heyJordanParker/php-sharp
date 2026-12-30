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
use crate::mir::Local;
use crate::mir::Pack;
use crate::mir::Place;
use crate::mir::Type;
use crate::walk::Node;
use crate::walk::each;

/// Where [`layouts::keyed`] holds the entries and their number, the removed ones included.
pub(super) const LISTED: u32 = 3;
const PLACES: u32 = 4;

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
        let Some((read, table)) = reads_same(place, key, value, kind) else {
            return Ok(None);
        };
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let Expression::Lookup(.., of) = read else {
            return Ok(None);
        };
        let (key, lent) = self.lend(key)?;
        let mark = self.kept.len();
        if !lent {
            self.keep(key);
        }
        let held = self.builder.build_load(pointer, self.locals[table.0], "")?;
        let word = self.word(key, kind)?;
        let slot = self.found(held, word, kind)?;
        let before = self.found.replace(Found { read, slot });
        let written = self.value(value);
        self.found = before;
        let written = written?;
        self.kept.truncate(mark);
        // The table holds the value, and so does what reads the assignment.
        self.retain(written)?;

        // What reads the key can hand the table out only by its value, so it is the same table still.
        let holders = self.builder.build_load(integer, held.into_pointer_value(), "")?.into_int_value();
        let alone = self.is_alone(holders)?;
        let there = self.builder.build_is_not_null(slot, "")?;
        let stays = self.builder.build_and(alone, there, "")?;
        let (writes, adds, after) = (self.block("writes"), self.block("adds"), self.block("after"));
        self.builder.build_conditional_branch(stays, writes, adds)?;
        self.builder.position_at_end(writes);
        if of.is_counted() {
            self.store(slot, written)?;
        } else {
            self.builder.build_store(slot, written)?;
        }
        self.let_go(key, lent)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(adds);
        if lent {
            self.retain(key)?;
        }
        self.add_entry(self.locals[table.0], (word, key), Some(written))?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);

        Ok(Some(written))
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

/// The one read of `key` in the local's table in what the write of the same key writes, and the local, where nothing
/// else in it can change the table or the key.
fn reads_same<'body>(
    place: &Place,
    key: &Expression,
    value: &'body Expression,
    kind: Type,
) -> Option<(&'body Expression, Local)> {
    fn bare(mut expression: &Expression) -> &Expression {
        while let Expression::At(_, inner) = expression {
            expression = inner;
        }

        expression
    }
    let Place::Local(table) = place else {
        return None;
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
                let same = matches!(bare(from), Expression::Local(from) if from == table) && bare(at) == key;
                plain &= same && *of != Type::Mixed;
                found.push(expression);
            }
            Expression::Assign(local, _) => plain &= *local != *table && *key != Expression::Local(*local),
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

    plain.then_some((read, *table))
}
