//! The record of each class value, as sharp/runtime reads it: its text, its flags, its base, an enum's backing type
//! and its interfaces. The table of records looks like an object no release ends, so a call passes it as one.

use inkwell::AddressSpace;
use inkwell::context::Context;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::types::BasicTypeEnum;
use inkwell::values::ArrayValue;
use inkwell::values::BasicValue;
use inkwell::values::PointerValue;
use inkwell::values::StructValue;

use super::layouts;
use super::literal_object;
use crate::mir;
use crate::mir::Facts;

/// Writes the records into the module, and gives the table that reaches them.
pub(super) fn write<'context>(
    context: &'context Context,
    module: &Module<'context>,
    literal: PointerValue<'context>,
    facts: &[Facts],
) -> PointerValue<'context> {
    let pointer = context.ptr_type(AddressSpace::default());
    let integer = context.i64_type();
    let text = |text: &[u8]| literal_object(context, module, literal, text);
    let optional = |found: &Option<Vec<u8>>| found.as_deref().map_or_else(|| pointer.const_null(), text);
    let records: Vec<StructValue<'context>> = facts
        .iter()
        .map(|facts| {
            let interfaces: Vec<PointerValue<'context>> =
                facts.interfaces.iter().map(|interface| text(interface)).collect();
            let listed = pointer.const_array(&interfaces);
            let list = constant(module, listed.get_type().into(), &listed, "interfaces");
            let variants: Vec<PointerValue<'context>> =
                facts.variants.iter().flat_map(|(tag, value)| [text(tag), text(value)]).collect();
            let named = pointer.const_array(&variants);
            let variants = constant(module, named.get_type().into(), &named, "variants");
            // The list `variants` gives, so that no program builds it.
            let listed = facts.variants.iter().map(|(_, value)| text(value)).collect::<Vec<_>>();
            let family =
                if listed.is_empty() { pointer.const_null() } else { literal_list(context, module, literal, &listed) };

            context.const_struct(
                &[
                    text(&facts.value).into(),
                    integer.const_int(facts.flags, false).into(),
                    optional(&facts.base).into(),
                    optional(&facts.backing).into(),
                    optional(&facts.family).into(),
                    optional(&facts.tag).into(),
                    list.into(),
                    integer.const_int(facts.interfaces.len() as u64, false).into(),
                    variants.into(),
                    integer.const_int(facts.variants.len() as u64, false).into(),
                    family.into(),
                ],
                false,
            )
        })
        .collect();
    let shape = context.struct_type(
        &[
            pointer.into(),
            integer.into(),
            pointer.into(),
            pointer.into(),
            pointer.into(),
            pointer.into(),
            pointer.into(),
            integer.into(),
            pointer.into(),
            integer.into(),
            pointer.into(),
        ],
        false,
    );
    let all = shape.const_array(&records);
    let held = constant(module, all.get_type().into(), &all, "records");
    let slots: Vec<_> = slots(facts).iter().map(|&at| context.i32_type().const_int(at.into(), false)).collect();
    let mask = integer.const_int(slots.len() as u64 - 1, false);
    let slots = context.i32_type().const_array(&slots);
    let slots = constant(module, slots.get_type().into(), &slots, "slots");
    let [count, held_table] = layouts::constant_start(context, layouts::LASTS, literal);
    let table = context.const_struct(
        &[
            count,
            held_table,
            integer.const_int(facts.len() as u64, false).into(),
            held.into(),
            slots.into(),
            mask.into(),
        ],
        false,
    );
    // Each call writes the count, so the table is no constant.
    let global = module.add_global(table.get_type(), None, "facts");
    global.set_initializer(&table);
    global.set_linkage(Linkage::Private);
    layouts::place_later(context, module, global, literal);

    global.as_pointer_value()
}

/// Adds a `List` of the texts that no release ends.
fn literal_list<'context>(
    context: &'context Context,
    module: &Module<'context>,
    literal: PointerValue<'context>,
    texts: &[PointerValue<'context>],
) -> PointerValue<'context> {
    let elements = context.ptr_type(AddressSpace::default()).const_array(texts);

    lasting_list(context, module, literal, elements, texts.len() as u64)
}

/// Adds a `List` of the constants that no release ends, as sharp/runtime lays one out: the holders, the table of a
/// literal, and the parts of its elements.
pub(super) fn lasting_list<'context>(
    context: &'context Context,
    module: &Module<'context>,
    literal: PointerValue<'context>,
    elements: ArrayValue<'context>,
    length: u64,
) -> PointerValue<'context> {
    let length = context.i64_type().const_int(length, false);
    let elements = constant(module, elements.get_type().into(), &elements, "elements");
    let [count, table] = layouts::constant_start(context, layouts::LASTS, literal);
    let object = context.const_struct(&[count, table, elements.into(), length.into(), length.into()], false);
    // Each holder writes the count, so the object is no constant.
    let global = module.add_global(object.get_type(), None, "list");
    global.set_initializer(&object);
    global.set_linkage(Linkage::Private);
    layouts::place_later(context, module, global, literal);

    global.as_pointer_value()
}

/// Adds the constant of the module that holds `value`, and gives where it is.
fn constant<'context>(
    module: &Module<'context>,
    shape: BasicTypeEnum<'context>,
    value: &dyn BasicValue<'context>,
    name: &str,
) -> PointerValue<'context> {
    let global = module.add_global(shape, None, name);
    global.set_initializer(value);
    global.set_constant(true);
    global.set_linkage(Linkage::Private);

    global.as_pointer_value()
}

/// The hash table of the records by their class values, as sharp/runtime's `class_value` reads it: a power of two of
/// slots, at least twice the records, each empty as 0 or the record's place and one more, from the slot its hash names
/// on.
fn slots(facts: &[Facts]) -> Vec<u32> {
    let mask = (facts.len() * 2).next_power_of_two() - 1;
    let mut slots = vec![0; mask + 1];
    for (at, facts) in (1u32..).zip(facts) {
        let mut slot = mir::text_hash(&facts.value) as usize & mask;
        while slots[slot] != 0 {
            slot = (slot + 1) & mask;
        }
        slots[slot] = at;
    }

    slots
}
