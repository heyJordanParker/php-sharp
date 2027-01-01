//! A [`Type::Packed`]: a `Map` or a `Set` whose entries sharp/runtime's `value::packed` holds in the bytes their types
//! need. The runtime looks a key up, and the code here reads and writes the entry.

use inkwell::AddressSpace;
use inkwell::IntPredicate;
use inkwell::module::Linkage;
use inkwell::types::BasicMetadataTypeEnum;
use inkwell::types::BasicTypeEnum;
use inkwell::values::BasicValueEnum;
use inkwell::values::FunctionValue;
use inkwell::values::IntValue;
use inkwell::values::PointerValue;

use super::Failure;
use super::Writer;
use super::layouts;
use super::value_type;
use crate::mir::Element;
use crate::mir::Pack;
use crate::mir::Type;

/// The words of an entry before its key.
const HEAD: u64 = 1;

/// A key as the runtime looks it up: where it lies, its hash and what the entries of its table are.
#[derive(Clone, Copy)]
pub(super) struct PackedKey<'context> {
    at: PointerValue<'context>,
    held: BasicValueEnum<'context>,
    hash: IntValue<'context>,
    pack: Pack,
}

/// The words of a key, with a bit for each that is a counted reference.
fn key_words(pack: Pack) -> (usize, u32) {
    match pack.key {
        Type::Struct(flat) => flat.words(),
        key => (1, key.is_counted().into()),
    }
}

/// The words of a value, with a bit for each that is a counted reference.
fn value_words(pack: Pack) -> (usize, u32) {
    match pack.value {
        None => (0, 0),
        Some(Element::Maybe) => (2, 0),
        Some(Element::Counted) => (1, 1),
        Some(Element::Flat(flat)) => flat.words(),
        Some(_) => (1, 0),
    }
}

fn words_of(pack: Pack) -> u64 {
    HEAD + (key_words(pack).0 + value_words(pack).0) as u64
}

impl<'context> Writer<'context, '_, '_> {
    fn packed_function(
        &self,
        name: &str,
        gives: Option<BasicTypeEnum<'context>>,
        takes: &[BasicMetadataTypeEnum<'context>],
    ) -> FunctionValue<'context> {
        self.module.get_function(name).unwrap_or_else(|| {
            let signature = match gives {
                Some(BasicTypeEnum::PointerType(gives)) => gives.fn_type(takes, false),
                Some(BasicTypeEnum::IntType(gives)) => gives.fn_type(takes, false),
                _ => self.context.void_type().fn_type(takes, false),
            };

            self.module.add_function(name, signature, None)
        })
    }

    /// The constant that says what the entries are, as `value::packed::Shape` lays it out.
    fn shape(&self, pack: Pack) -> Result<PointerValue<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let half = self.context.i32_type();
        let ((key, held), (value, counted)) = (key_words(pack), value_words(pack));
        let counted = u64::from(held) | (u64::from(counted) << key);
        // An object with no `==` is told from another by its address, as a number is.
        let kind = match pack.key {
            Type::Text => 1,
            Type::Struct(_) => 2,
            _ => 0,
        };
        let keying = pack.keyed.map_or_else(String::new, |(equals, _)| format!(".{equals}"));
        let copy = if self.shared { ".shared" } else { "" };
        let name = format!("shape.{key}.{value}.{counted}.{kind}{keying}{copy}");
        if let Some(shape) = self.module.get_global(&name) {
            return Ok(shape.as_pointer_value());
        }
        let equals = pack.keyed.map(|(equals, _)| self.compares(equals, *pack.key)).transpose()?;
        let number = |number: u64| half.const_int(number, false).into();
        let parts = [
            number(key as u64),
            number(value as u64),
            number(counted),
            number(kind),
            equals.unwrap_or_else(|| pointer.const_null()).into(),
        ];
        let held = self.context.const_struct(&parts, false);
        let shape = self.module.add_global(held.get_type(), None, &name);
        shape.set_initializer(&held);
        shape.set_constant(true);
        shape.set_linkage(Linkage::Private);

        Ok(shape.as_pointer_value())
    }

    /// The `==` of a key's class, as the runtime calls it on where two keys lie.
    fn compares(&self, equals: usize, key: Type) -> Result<PointerValue<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let name = format!("compares.{equals}{}", if self.shared { ".shared" } else { "" });
        if let Some(written) = self.module.get_function(&name) {
            return Ok(written.as_global_value().as_pointer_value());
        }
        let signature = self.context.i8_type().fn_type(&[pointer.into(); 2], false);
        let written = self.module.add_function(&name, signature, Some(Linkage::Private));
        let after = self.current()?;
        self.builder.position_at_end(self.context.append_basic_block(written, "entry"));
        let missing = || Failure::new("a function that compares a key gives nothing");
        let mut passed = Vec::with_capacity(2);
        for place in 0..2 {
            let key_at = written.get_nth_param(place).ok_or_else(missing)?.into_pointer_value();
            passed.push(self.load_element(value_type(self.context, key), key_at)?.into());
        }
        let given = self.builder.build_call(self.program_function(equals), &passed, "")?;
        let given = given.try_as_basic_value().basic().ok_or_else(missing)?.into_struct_value();
        // The function throws nothing, as what it does says.
        let same = self.builder.build_extract_value(given, 0, "")?.into_int_value();
        let same = self.builder.build_int_z_extend(same, self.context.i8_type(), "")?;
        self.builder.build_return(Some(&same))?;
        self.builder.position_at_end(after);

        Ok(written.as_global_value().as_pointer_value())
    }

    pub(super) fn packed_key(&self, key: BasicValueEnum<'context>, pack: Pack) -> Result<PackedKey<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let integer = self.context.i64_type();
        let at = self.room(key.get_type())?;
        self.store_element(at, key)?;
        let hash = match (pack.keyed, key) {
            (Some((_, hash)), key) => {
                let given = self.builder.build_call(self.program_function(hash), &[key.into()], "")?;
                let given = given.try_as_basic_value().basic().ok_or(Failure::new("a `hash()` gives nothing"))?;
                let hash = self.builder.build_extract_value(given.into_struct_value(), 0, "")?.into_int_value();

                self.builder.build_and(hash, integer.const_int(u64::from(u32::MAX), false), "")?
            }
            (None, BasicValueEnum::IntValue(number)) => number,
            (None, key) if *pack.key == Type::Text => {
                let hash = self.packed_function("sharp_packed_hash_text", Some(integer.into()), &[pointer.into()]);

                self.called(hash, &[key.into()])?.into_int_value()
            }
            (None, key) => self.builder.build_ptr_to_int(key.into_pointer_value(), integer, "")?,
        };

        Ok(PackedKey { at, held: key, hash, pack })
    }

    /// The entry of the key, or null.
    fn entry_of(
        &self,
        table: BasicValueEnum<'context>,
        key: PackedKey<'context>,
    ) -> Result<PointerValue<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let integer = self.context.i64_type();
        let size = integer.const_int(words_of(key.pack), false);
        let gives = Some(pointer.into());
        let entry = if let Some((equals, _)) = key.pack.keyed {
            let takes = [pointer.into(), pointer.into(), integer.into(), integer.into(), pointer.into()];
            let find = self.packed_function("sharp_packed_find_fields", gives, &takes);
            let equals = self.compares(equals, *key.pack.key)?;

            self.called(find, &[table.into(), key.at.into(), key.hash.into(), size.into(), equals.into()])
        } else if *key.pack.key == Type::Text {
            let takes = [pointer.into(), pointer.into(), integer.into(), integer.into()];
            let find = self.packed_function("sharp_packed_find_text", gives, &takes);

            self.called(find, &[table.into(), key.held.into(), key.hash.into(), size.into()])
        } else {
            let takes = [pointer.into(), integer.into(), integer.into()];
            let find = self.packed_function("sharp_packed_find_int", gives, &takes);

            self.called(find, &[table.into(), key.hash.into(), size.into()])
        };

        Ok(entry?.into_pointer_value())
    }

    /// Where the value of the entry is, or its key.
    fn within_entry(
        &self,
        entry: PointerValue<'context>,
        pack: Pack,
        key: bool,
    ) -> Result<PointerValue<'context>, Failure> {
        let integer = self.context.i64_type();
        let words = HEAD + if key { 0 } else { key_words(pack).0 as u64 };
        let words = integer.const_int(words, false);

        // SAFETY: each entry holds its head, then its key and then its value.
        Ok(unsafe { self.builder.build_gep(integer, entry, &[words], "")? })
    }

    /// Where the key's value is in the table, or null.
    pub(super) fn packed_slot(
        &self,
        table: BasicValueEnum<'context>,
        key: PackedKey<'context>,
    ) -> Result<PointerValue<'context>, Failure> {
        let entry = self.entry_of(table, key)?;
        let slot = self.within_entry(entry, key.pack, false)?;
        let missing = self.builder.build_is_null(entry, "")?;

        Ok(self.builder.build_select(missing, entry, slot, "")?.into_pointer_value())
    }

    /// The entry at a place the table has.
    pub(super) fn packed_at(
        &self,
        table: PointerValue<'context>,
        place: IntValue<'context>,
        pack: Pack,
        part: Option<bool>,
    ) -> Result<PointerValue<'context>, Failure> {
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let start = self.builder.build_struct_gep(layouts::keyed(self.context), table, super::entries::LISTED, "")?;
        let start = self.builder.build_load(pointer, start, "")?.into_pointer_value();
        let words = self.builder.build_int_mul(place, integer.const_int(words_of(pack), false), "")?;
        // SAFETY: the place is one the table has, as the loop that reads it counts them.
        let entry = unsafe { self.builder.build_in_bounds_gep(integer, start, &[words], "")? };

        part.map_or(Ok(entry), |key| self.within_entry(entry, pack, key))
    }

    /// The one table of no entries that the program holds of the shape.
    pub(super) fn new_packed(&self, pack: Pack) -> Result<BasicValueEnum<'context>, Failure> {
        let (integer, half) = (self.context.i64_type(), self.context.i32_type());
        let pointer = self.context.ptr_type(AddressSpace::default());
        let shape = self.shape(pack)?;
        let name = format!("empty.{}.{}", shape.get_name().to_string_lossy(), pack.leads);
        if let Some(empty) = self.module.get_global(&name) {
            return Ok(empty.as_pointer_value().into());
        }
        let outside = |name: &str| {
            let found = self.module.get_global(name);

            found.unwrap_or_else(|| self.module.add_global(self.context.i8_type(), None, name)).as_pointer_value()
        };
        let table = if pack.leads { outside("sharp_leading_entries") } else { self.literal };
        let parts: [BasicValueEnum<'context>; 9] = [
            integer.const_int(layouts::HELD_FOR_GOOD, false).into(),
            table.into(),
            integer.const_zero().into(),
            // A place that holds no entry, as an address that is no null.
            integer.const_int(8, false).const_to_pointer(pointer).into(),
            integer.const_zero().into(),
            half.const_zero().into(),
            // The shift that leaves one of the two chains.
            half.const_int(63, false).into(),
            outside("sharp_no_heads").into(),
            shape.into(),
        ];
        let object = self.context.const_struct(&parts, false);
        // Each holder writes the count, so the object is no constant.
        let empty = self.module.add_global(object.get_type(), None, &name);
        empty.set_initializer(&object);
        empty.set_linkage(Linkage::Private);

        Ok(empty.as_pointer_value().into())
    }

    /// Adds or replaces the entry of the key in the table the slot holds, which takes both. It says whether it is new.
    pub(super) fn put_packed(
        &self,
        slot: PointerValue<'context>,
        (key, held): (PackedKey<'context>, BasicValueEnum<'context>),
        value: Option<BasicValueEnum<'context>>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let truth = self.context.bool_type();
        let table = self.builder.build_load(pointer, slot, "")?;
        let holders = self.builder.build_load(integer, table.into_pointer_value(), "")?.into_int_value();
        let alone = self.is_alone(holders)?;
        let before = self.current()?;
        let (copies, goes_on) = (self.block("copies"), self.block("goes_on"));
        self.builder.build_conditional_branch(alone, goes_on, copies)?;
        self.builder.position_at_end(copies);
        let own = self.packed_function("sharp_packed_own", Some(pointer.into()), &[pointer.into()]);
        let own = self.called(own, &[table.into()])?;
        self.builder.build_store(slot, own)?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);
        let phi = self.builder.build_phi(pointer, "")?;
        phi.add_incoming(&[(&table, before), (&own, copies)]);
        let table = phi.as_basic_value();

        let entry = self.entry_of(table, key)?;
        let there = self.builder.build_is_not_null(entry, "")?;
        let (writes, adds, after) = (self.block("writes"), self.block("adds"), self.block("after"));
        self.builder.build_conditional_branch(there, writes, adds)?;
        self.builder.position_at_end(adds);
        let add = self.packed_function("sharp_packed_add", Some(pointer.into()), &[pointer.into(), integer.into()]);
        let grown = self.called(add, &[table.into(), key.hash.into()])?.into_pointer_value();
        self.builder.build_store(slot, grown)?;
        let places = self.builder.build_struct_gep(layouts::keyed(self.context), grown, super::entries::PLACES, "")?;
        let places = self.builder.build_load(integer, places, "")?.into_int_value();
        let last = self.builder.build_int_sub(places, integer.const_int(1, false), "")?;
        let added = self.packed_at(grown, last, key.pack, None)?;
        self.store_element(self.within_entry(added, key.pack, true)?, held)?;
        if let Some(value) = value {
            self.store_element(self.within_entry(added, key.pack, false)?, value)?;
        }
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(writes);
        if let Some(value) = value {
            let place = self.within_entry(entry, key.pack, false)?;
            if value_words(key.pack).1 != 0 {
                self.store(place, value)?;
            } else {
                self.store_element(place, value)?;
            }
        }
        self.release(held)?;
        let written = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let new = self.builder.build_phi(truth, "")?;
        new.add_incoming(&[(&truth.const_all_ones(), adds), (&truth.const_zero(), written)]);

        Ok(new.as_basic_value())
    }

    pub(super) fn remove_packed(
        &self,
        slot: PointerValue<'context>,
        key: PackedKey<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let takes = [pointer.into(), pointer.into(), self.context.i64_type().into()];
        let remove = self.packed_function("sharp_packed_remove", Some(self.context.bool_type().into()), &takes);

        self.called(remove, &[slot.into(), key.at.into(), key.hash.into()])
    }

    pub(super) fn clear_packed(&self, slot: PointerValue<'context>) -> Result<(), Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let clear = self.packed_function("sharp_packed_clear", None, &[pointer.into()]);
        self.builder.build_call(clear, &[slot.into()], "")?;

        Ok(())
    }

    /// The `List` of the keys, or of the values, which are of the type.
    pub(super) fn listed_packed(
        &self,
        table: BasicValueEnum<'context>,
        pack: Pack,
        kind: Type,
        keys: bool,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        if keys {
            let truth = self.context.bool_type();
            let list = self.packed_function("sharp_packed_keys", Some(pointer.into()), &[pointer.into(), truth.into()]);
            let leads = matches!(pack.key, Type::Struct(flat) if flat.leads());

            return self.called(list, &[table.into(), truth.const_int(leads.into(), false).into()]);
        }
        if let Some(Element::Flat(flat)) = pack.value {
            let truth = self.context.bool_type();
            let takes = [pointer.into(), truth.into()];
            let list = self.packed_function("sharp_packed_values_of_fields", Some(pointer.into()), &takes);

            return self.called(list, &[table.into(), truth.const_int(flat.leads().into(), false).into()]);
        }
        let integer = self.context.i64_type();
        let list = self.packed_function("sharp_packed_values", Some(pointer.into()), &[pointer.into(), integer.into()]);
        let size = integer.const_int(if kind == Type::Bool { 1 } else { 8 }, false);

        self.called(list, &[table.into(), size.into()])
    }

    /// Whether the entry was removed.
    pub(super) fn packed_is_gone(&self, entry: PointerValue<'context>) -> Result<IntValue<'context>, Failure> {
        let half = self.context.i32_type();
        let next = self.builder.build_load(half, entry, "")?.into_int_value();
        let gone = half.const_int(super::entries::GONE, false);

        Ok(self.builder.build_int_compare(IntPredicate::EQ, next, gone, "")?)
    }
}
