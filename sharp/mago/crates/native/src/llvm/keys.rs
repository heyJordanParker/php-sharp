//! The functions sharp/runtime calls to compare two objects as keys, as `value::Keying` lays them out, and whether any
//! of them can throw.

use std::collections::BTreeSet;

use inkwell::AddressSpace;
use inkwell::context::Context;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::values::BasicValueEnum;
use inkwell::values::FunctionValue;
use inkwell::values::PointerValue;

use super::Failure;
use super::borrow;
use super::borrow::Node;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Unary;

/// Whether the `==` or the `hash()` of a class that keys a `Map` or a `Set` can throw, so code that looks a key up has
/// to ask.
pub(super) fn may_throw(program: &Program) -> bool {
    let mut seen = BTreeSet::new();
    let mut pending: Vec<usize> =
        program.classes.iter().filter_map(|class| class.keyed).flat_map(|(one, two)| [one.0, two.0]).collect();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let function = &program.functions[id];
        let mut throws = function.asynchronous || function.yields.is_some();
        borrow::each_in(&function.body, &mut |node| {
            throws |= match node {
                Node::Begin | Node::End => false,
                Node::Statement(statement) => !matches!(
                    statement,
                    Statement::Line(_) | Statement::Set(..) | Statement::If { .. } | Statement::Return(_)
                ),
                Node::Expression(expression) => match expression {
                    Expression::Int(_)
                    | Expression::Float(_)
                    | Expression::Bool(_)
                    | Expression::Text(_)
                    | Expression::Null(_)
                    | Expression::Local(_)
                    | Expression::At(..)
                    | Expression::Field(..)
                    | Expression::Assign(..)
                    | Expression::And(..)
                    | Expression::Or(..)
                    | Expression::IsNull(_)
                    | Expression::Conditional(..)
                    | Expression::Unary(Unary::Not, _) => false,
                    Expression::Binary(operator, ..) => !matches!(
                        operator,
                        Binary::Equal
                            | Binary::NotEqual
                            | Binary::Less
                            | Binary::LessOrEqual
                            | Binary::Greater
                            | Binary::GreaterOrEqual
                            | Binary::Compare
                    ),
                    Expression::Runtime(symbol, ..) => !matches!(
                        *symbol,
                        "sharp_hash_int"
                            | "sharp_hash_float"
                            | "sharp_hash_bool"
                            | "sharp_hash_text"
                            | "sharp_crc32"
                            | "sharp_decimal_text"
                            | "sharp_decimal_compare"
                    ),
                    Expression::Call(function, _) => {
                        pending.push(function.0);
                        false
                    }
                    _ => true,
                },
            };
        });
        if throws {
            return true;
        }
    }

    false
}

/// The C function over `function`, which compares two objects when `compares`, and hashes one otherwise, and leaves
/// what it throws for the code that asked for the key.
pub(super) fn adapter<'context>(
    context: &'context Context,
    module: &Module<'context>,
    function: FunctionValue<'context>,
    compares: bool,
) -> Result<PointerValue<'context>, Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let signature = if compares {
        context.i8_type().fn_type(&[pointer.into(), pointer.into()], false)
    } else {
        context.i64_type().fn_type(&[pointer.into()], false)
    };
    let written = module.add_function("keyed", signature, Some(Linkage::Private));
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(written, "entry"));
    let taken: Vec<_> = written.get_param_iter().map(Into::into).collect();
    let given = builder.build_call(function, &taken, "")?.try_as_basic_value().basic();
    let missing = || Failure::new("a function that compares a key gives nothing");
    let given = given.ok_or_else(missing)?.into_struct_value();
    let thrown = builder.build_extract_value(given, 1, "")?;
    let threw = module.get_function("sharp_key_threw").unwrap_or_else(|| {
        module.add_function("sharp_key_threw", context.void_type().fn_type(&[pointer.into()], false), None)
    });
    let (leaves, goes_on) =
        (context.append_basic_block(written, "throws"), context.append_basic_block(written, "goes_on"));
    let fine = builder.build_is_null(thrown.into_pointer_value(), "")?;
    builder.build_conditional_branch(fine, goes_on, leaves)?;
    builder.position_at_end(leaves);
    builder.build_call(threw, &[thrown.into()], "")?;
    builder.build_unconditional_branch(goes_on)?;
    builder.position_at_end(goes_on);
    let value = builder.build_extract_value(given, 0, "")?.into_int_value();
    let value: BasicValueEnum<'context> =
        if compares { builder.build_int_z_extend(value, context.i8_type(), "")?.into() } else { value.into() };
    builder.build_return(Some(&value))?;

    Ok(written.as_global_value().as_pointer_value())
}
