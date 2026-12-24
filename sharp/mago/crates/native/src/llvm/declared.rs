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
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;

/// The method the front names a class's maker, which a `new` of its name runs.
pub(super) const MAKES: &[u8] = b"new object";

/// The classes PHP itself declares to be thrown.
const THROWN_BY_PHP: [&[u8]; 25] = [
    b"Exception",
    b"ErrorException",
    b"RuntimeException",
    b"LogicException",
    b"JsonException",
    b"InvalidArgumentException",
    b"DomainException",
    b"LengthException",
    b"OutOfRangeException",
    b"BadFunctionCallException",
    b"BadMethodCallException",
    b"RangeException",
    b"OutOfBoundsException",
    b"OverflowException",
    b"UnderflowException",
    b"UnexpectedValueException",
    b"Error",
    b"TypeError",
    b"ValueError",
    b"ArithmeticError",
    b"AssertionError",
    b"DivisionByZeroError",
    b"ArgumentCountError",
    b"CompileError",
    b"ParseError",
];

/// The tag of an object, as sharp/runtime writes it.
const OBJECT_TAG: u64 = 6;

/// A method the text can call, and the wrapper that takes its arguments as values of any type.
pub(super) struct Wrapper {
    pub class: Vec<u8>,
    pub method: Vec<u8>,
    /// The place of the method's function in the program.
    pub place: usize,
    pub function: Function,
}

/// Whether a value of any type casts to the type, and the type boxes to one.
const fn casts(kind: Type) -> bool {
    matches!(kind, Type::Int | Type::Float | Type::Bool | Type::Mixed | Type::Text | Type::Array)
}

fn boxed(kind: Type, value: Expression) -> Expression {
    if kind == Type::Mixed { value } else { Expression::Boxed(kind, Box::new(value)) }
}

/// The wrapper of each method whose values cast. An object is passed only first, as the one a method is called on.
pub(super) fn wrappers(program: &Program) -> Vec<Wrapper> {
    let wrapper = |(place, function): (usize, &Function)| {
        let at = function.name.windows(2).position(|pair| pair == b"::")?;
        let taken = &function.locals[..function.parameters];
        let gives = function.returns.iter().all(|kind| casts(*kind) || *kind == Type::Object);
        // PHP's own exceptions take another as `?Throwable`, which the trampoline checks.
        let thrown = function.name[at + 2..] == *MAKES && THROWN_BY_PHP.contains(&&function.name[..at]);
        let accepted = taken
            .iter()
            .enumerate()
            .all(|(index, kind)| casts(*kind) || (*kind == Type::Object && (index == 0 || thrown)));
        if function.asynchronous || !gives || !accepted {
            return None;
        }
        let (class, method) = (&function.name[..at], &function.name[at + 2..]);
        // What makes an object is called by name with the constructor's arguments, so the wrapper makes the object.
        let taken = if method == MAKES { &taken[1..] } else { taken };
        let arguments = taken.iter().enumerate().map(|(index, kind)| {
            let held = Expression::Local(Local(index));
            if matches!(kind, Type::Mixed | Type::Object) { held } else { Expression::Cast(*kind, Box::new(held)) }
        });
        let arguments = arguments.collect();
        let body = if method == MAKES {
            let id = ClassId(program.classes.iter().position(|held| held.name == class)?);
            let new = Expression::New(id, FunctionId(place), arguments);
            vec![Statement::Return(Some(boxed(Type::Object, new)))]
        } else {
            let call = Expression::Call(FunctionId(place), arguments);
            match function.returns {
                Some(kind) => vec![Statement::Return(Some(boxed(kind, call)))],
                None => vec![Statement::Evaluate(call), Statement::Return(Some(Expression::Null(Type::Mixed)))],
            }
        };

        Some(Wrapper {
            class: class.to_vec(),
            method: method.to_vec(),
            place,
            function: Function {
                name: [b"named.", function.name.as_slice()].concat(),
                parameters: taken.len(),
                locals: taken.iter().map(|kind| given(*kind)).collect(),
                returns: Some(Type::Mixed),
                asynchronous: false,
                body,
            },
        })
    };

    program.functions.iter().enumerate().filter_map(wrapper).collect()
}

/// The type a wrapper takes a parameter of the type as.
fn given(kind: Type) -> Type {
    if kind == Type::Object { Type::Object } else { Type::Mixed }
}

/// What reads each property of a class as a value of any type, for each whose type boxes to one.
pub(super) fn readers(program: &Program, class: usize) -> Vec<(usize, Function)> {
    let Some(held) = program.classes.get(class) else {
        return Vec::new();
    };
    let reads = held.fields.iter().enumerate().filter(|(_, kind)| casts(**kind) || **kind == Type::Object);

    reads
        .map(|(at, kind)| {
            let object = Expression::Local(Local(0));
            let field = Expression::Field(Box::new(object), ClassId(class), at);
            let function = Function {
                name: [b"read.", held.name.as_slice(), at.to_string().as_bytes()].concat(),
                parameters: 1,
                locals: vec![Type::Object],
                returns: Some(Type::Mixed),
                asynchronous: false,
                body: vec![Statement::Return(Some(boxed(*kind, field)))],
            };

            (at, function)
        })
        .collect()
}

/// The wrapper's function, before its body is written.
pub(super) fn declared<'context>(
    context: &'context Context,
    module: &Module<'context>,
    function: &Function,
) -> FunctionValue<'context> {
    let taken = &function.locals[..function.parameters];
    let parameters: Vec<_> = taken.iter().map(|kind| value_type(context, *kind).into()).collect();
    let signature = signature(context, Some(Type::Mixed), &parameters);

    module.add_function(&String::from_utf8_lossy(&function.name), signature, Some(Linkage::Internal))
}

/// The function the table calls: it copies what the array holds, null past its end, and runs the wrapper.
pub(super) fn called<'context>(
    context: &'context Context,
    module: &Module<'context>,
    wrapper: FunctionValue<'context>,
    taken: &[Type],
) -> Result<PointerValue<'context>, Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let integer = context.i64_type();
    let mixed = value_type(context, Type::Mixed);
    let table = [pointer.into(), pointer.into(), integer.into()];
    let function =
        module.add_function("called", mixed.into_struct_type().fn_type(&table, false), Some(Linkage::Internal));
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(function, "entry"));
    let arguments = function.get_nth_param(1).ok_or(Failure::new("a function has no parameter"))?;
    let count = function.get_nth_param(2).ok_or(Failure::new("a function has no parameter"))?.into_int_value();
    let mut values = Vec::new();
    for (index, kind) in (0u32..).zip(taken) {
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
        if *kind != Type::Object {
            values.push(builder.build_load(mixed, held, "")?.into());
            continue;
        }
        if index > 0 {
            let checks = module.get_function("sharp_throwable_or_null").unwrap_or_else(|| {
                let signature = pointer.fn_type(&[mixed.into()], false);
                module.add_function("sharp_throwable_or_null", signature, None)
            });
            let value = builder.build_load(mixed, held, "")?;
            let object = builder.build_call(checks, &[value.into()], "")?.try_as_basic_value().basic();
            values.push(object.ok_or(Failure::new("a runtime function gives no value"))?.into());
            continue;
        }
        let value = builder.build_load(mixed, held, "")?.into_struct_value();
        let word = builder.build_extract_value(value, 0, "")?.into_int_value();
        let tag = builder.build_extract_value(value, 1, "")?.into_int_value();
        let is = builder.build_int_compare(IntPredicate::EQ, tag, integer.const_int(OBJECT_TAG, false), "")?;
        let object = context.append_basic_block(function, "object");
        let other = context.append_basic_block(function, "other");
        builder.build_conditional_branch(is, object, other)?;
        builder.position_at_end(other);
        let stops = module
            .get_function("sharp_not_object")
            .unwrap_or_else(|| module.add_function("sharp_not_object", context.void_type().fn_type(&[], false), None));
        builder.build_call(stops, &[], "")?;
        builder.build_unreachable()?;
        builder.position_at_end(object);
        values.push(builder.build_int_to_ptr(word, pointer, "")?.into());
    }
    let result = builder.build_call(wrapper, &values, "")?.try_as_basic_value().basic();
    let pair = result.ok_or(Failure::new("a function gives no result"))?.into_struct_value();
    let thrown = builder.build_extract_value(pair, 1, "")?.into_pointer_value();
    let ends = context.append_basic_block(function, "throws");
    let returns = context.append_basic_block(function, "returns");
    let fine = builder.build_is_null(thrown, "")?;
    builder.build_conditional_branch(fine, returns, ends)?;
    builder.position_at_end(ends);
    let raise = module.get_function("sharp_raise").unwrap_or_else(|| {
        module.add_function("sharp_raise", context.void_type().fn_type(&[pointer.into()], false), None)
    });
    builder.build_call(raise, &[thrown.into()], "")?;
    builder.build_return(Some(&mixed.into_struct_type().const_zero()))?;
    builder.position_at_end(returns);
    builder.build_return(Some(&builder.build_extract_value(pair, 0, "")?))?;

    Ok(function.as_global_value().as_pointer_value())
}

/// What the table reads a property with: the reader releases the object it takes, so it gets a holder of its own.
pub(super) fn read<'context>(
    context: &'context Context,
    module: &Module<'context>,
    reader: FunctionValue<'context>,
    retain: FunctionValue<'context>,
) -> Result<PointerValue<'context>, Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let mixed = value_type(context, Type::Mixed).into_struct_type();
    let function = module.add_function("reads", mixed.fn_type(&[pointer.into()], false), Some(Linkage::Internal));
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(function, "entry"));
    let object = function.get_nth_param(0).ok_or(Failure::new("a function has no parameter"))?;
    builder.build_call(retain, &[object.into()], "")?;
    let result = builder.build_call(reader, &[object.into()], "")?.try_as_basic_value().basic();
    let pair = result.ok_or(Failure::new("a function gives no result"))?.into_struct_value();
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
