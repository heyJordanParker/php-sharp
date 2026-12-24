//! Puts a program's static methods in sharp/runtime's table of names, where the text it runs finds them.
//!
//! The table calls every function one way, with values of any type. So each method gets a wrapper in the middle form,
//! which casts the values to its parameters' types and boxes its result, and a second one that reads the table's array.

use inkwell::AddressSpace;
use inkwell::IntPredicate;
use inkwell::context::Context;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::values::FunctionValue;
use inkwell::values::PointerValue;

use crate::llvm::Failure;
use crate::llvm::signature;
use crate::llvm::value_type;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;

/// A method the text can call, and the wrapper that takes its arguments as values of any type.
pub(super) struct Wrapper {
    pub class: Vec<u8>,
    pub method: Vec<u8>,
    pub function: Function,
}

/// Whether a value of any type casts to the type, and the type boxes to one.
const fn casts(kind: Type) -> bool {
    matches!(kind, Type::Int | Type::Float | Type::Bool | Type::Mixed | Type::Text | Type::Array)
}

fn boxed(kind: Type, value: Expression) -> Expression {
    if kind == Type::Mixed { value } else { Expression::Boxed(kind, Box::new(value)) }
}

/// The wrapper of each static method whose values cast.
pub(super) fn wrappers(program: &Program) -> Vec<Wrapper> {
    let wrapper = |(place, function): (usize, &Function)| {
        let at = function.name.windows(2).position(|pair| pair == b"::")?;
        let taken = &function.locals[..function.parameters];
        if function.asynchronous || !taken.iter().chain(&function.returns).all(|kind| casts(*kind)) {
            return None;
        }
        let arguments = taken.iter().enumerate().map(|(index, kind)| {
            let given = Expression::Local(Local(index));
            if *kind == Type::Mixed { given } else { Expression::Cast(*kind, Box::new(given)) }
        });
        let call = Expression::Call(FunctionId(place), arguments.collect());
        let body = match function.returns {
            Some(kind) => vec![Statement::Return(Some(boxed(kind, call)))],
            None => vec![Statement::Evaluate(call), Statement::Return(Some(Expression::Null(Type::Mixed)))],
        };

        Some(Wrapper {
            class: function.name[..at].to_vec(),
            method: function.name[at + 2..].to_vec(),
            function: Function {
                name: [b"named.", function.name.as_slice()].concat(),
                parameters: function.parameters,
                locals: vec![Type::Mixed; function.parameters],
                returns: Some(Type::Mixed),
                asynchronous: false,
                body,
            },
        })
    };

    program.functions.iter().enumerate().filter_map(wrapper).collect()
}

/// The wrapper's function, before its body is written.
pub(super) fn declared<'context>(
    context: &'context Context,
    module: &Module<'context>,
    wrapper: &Wrapper,
) -> FunctionValue<'context> {
    let mixed = value_type(context, Type::Mixed);
    let parameters = vec![mixed.into(); wrapper.function.parameters];
    let signature = signature(context, Some(Type::Mixed), &parameters);

    module.add_function(&String::from_utf8_lossy(&wrapper.function.name), signature, Some(Linkage::Internal))
}

/// The function the table calls: it copies what the array holds, null past its end, and runs the wrapper.
pub(super) fn called<'context>(
    context: &'context Context,
    module: &Module<'context>,
    wrapper: FunctionValue<'context>,
    parameters: u32,
    uncaught: FunctionValue<'context>,
) -> Result<PointerValue<'context>, Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let integer = context.i64_type();
    let mixed = value_type(context, Type::Mixed);
    let taken = [pointer.into(), pointer.into(), integer.into()];
    let function =
        module.add_function("called", mixed.into_struct_type().fn_type(&taken, false), Some(Linkage::Internal));
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(function, "entry"));
    let arguments = function.get_nth_param(1).ok_or(Failure::new("a function has no parameter"))?;
    let count = function.get_nth_param(2).ok_or(Failure::new("a function has no parameter"))?.into_int_value();
    let mut values = Vec::new();
    for index in 0..parameters {
        let held = builder.build_alloca(mixed, "argument")?;
        builder.build_store(held, mixed.const_zero())?;
        let given = context.append_basic_block(function, "given");
        let kept = context.append_basic_block(function, "kept");
        let place = integer.const_int(u64::from(index), false);
        let there = builder.build_int_compare(IntPredicate::UGT, count, place, "")?;
        builder.build_conditional_branch(there, given, kept)?;
        builder.position_at_end(given);
        // SAFETY: the caller's array holds `count` values, and the index is below it.
        let slot = unsafe { builder.build_gep(mixed, arguments.into_pointer_value(), &[place], "")? };
        let value = builder.build_load(mixed, slot, "")?;
        builder.build_store(held, value)?;
        builder.build_unconditional_branch(kept)?;
        builder.position_at_end(kept);
        values.push(builder.build_load(mixed, held, "")?.into());
    }
    let result = builder.build_call(wrapper, &values, "")?.try_as_basic_value().basic();
    let pair = result.ok_or(Failure::new("a function gives no result"))?.into_struct_value();
    let thrown = builder.build_extract_value(pair, 1, "")?.into_pointer_value();
    let ends = context.append_basic_block(function, "throws");
    let returns = context.append_basic_block(function, "returns");
    let fine = builder.build_is_null(thrown, "")?;
    builder.build_conditional_branch(fine, returns, ends)?;
    builder.position_at_end(ends);
    builder.build_call(uncaught, &[thrown.into()], "")?;
    builder.build_unreachable()?;
    builder.position_at_end(returns);
    builder.build_return(Some(&builder.build_extract_value(pair, 0, "")?))?;

    Ok(function.as_global_value().as_pointer_value())
}

/// Declares each method before the program's `main` runs, as one of the object's constructors.
pub(super) fn register<'context>(
    context: &'context Context,
    module: &Module<'context>,
    constructor: FunctionValue<'context>,
) {
    let pointer = context.ptr_type(AddressSpace::default());
    let priority = context.i32_type().const_int(0xFFFF, false);
    let function = constructor.as_global_value().as_pointer_value();
    let entry = context.const_struct(&[priority.into(), function.into(), pointer.const_null().into()], false);
    let entries = entry.get_type().const_array(&[entry]);
    let global = module.add_global(entries.get_type(), None, "llvm.global_ctors");
    global.set_initializer(&entries);
    global.set_linkage(Linkage::Appending);
}
