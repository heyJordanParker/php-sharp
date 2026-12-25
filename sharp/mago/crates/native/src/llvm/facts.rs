//! The record of each class value, as sharp/runtime reads it: its text, its flags, its base, an enum's backing type
//! and its interfaces. The table of records looks like an object no release ends, so a call passes it as one.

use inkwell::AddressSpace;
use inkwell::context::Context;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::values::PointerValue;
use inkwell::values::StructValue;

use super::literal_object;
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
            let list = module.add_global(listed.get_type(), None, "interfaces");
            list.set_initializer(&listed);
            list.set_constant(true);
            list.set_linkage(Linkage::Private);

            context.const_struct(
                &[
                    text(&facts.value).into(),
                    integer.const_int(facts.flags, false).into(),
                    optional(&facts.base).into(),
                    optional(&facts.backing).into(),
                    optional(&facts.family).into(),
                    optional(&facts.tag).into(),
                    list.as_pointer_value().into(),
                    integer.const_int(facts.interfaces.len() as u64, false).into(),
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
        ],
        false,
    );
    let all = shape.const_array(&records);
    let held = module.add_global(all.get_type(), None, "records");
    held.set_initializer(&all);
    held.set_constant(true);
    held.set_linkage(Linkage::Private);
    let table = context.const_struct(
        &[
            integer.const_int(1 << 62, false).into(),
            literal.into(),
            integer.const_int(facts.len() as u64, false).into(),
            held.as_pointer_value().into(),
        ],
        false,
    );
    // Each call writes the count, so the table is no constant.
    let global = module.add_global(table.get_type(), None, "facts");
    global.set_initializer(&table);
    global.set_linkage(Linkage::Private);

    global.as_pointer_value()
}
