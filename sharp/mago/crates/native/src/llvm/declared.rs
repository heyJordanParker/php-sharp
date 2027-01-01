//! Puts a program's static methods in sharp/runtime's table of names, where the text it runs finds them.
//!
//! The table calls every function one way, with values of any type. So each method gets a wrapper in the middle form,
//! which casts the values to its parameters' types and boxes its result, and a second one that reads the table's array.

use inkwell::AddressSpace;
use inkwell::IntPredicate;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::values::AnyValue;
use inkwell::values::FunctionValue;
use inkwell::values::PointerValue;

use crate::llvm::Failure;
use crate::llvm::signature;
use crate::llvm::value_type;
use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Taken;
use crate::mir::Type;

/// Writes the call that tells the runtime what declares the program's names, which it runs at the first look for one.
pub(super) fn names<'context>(
    context: &'context Context,
    module: &Module<'context>,
    builder: &Builder<'context>,
    declare: FunctionValue<'context>,
) -> Result<(), Failure> {
    let takes = context.void_type().fn_type(&[context.ptr_type(AddressSpace::default()).into()], false);
    let names = module.add_function("sharp_names", takes, None);
    builder.build_call(names, &[declare.as_global_value().as_pointer_value().into()], "")?;

    Ok(())
}

/// The method the front names a class's maker, which a `new` of its name runs.
pub(super) const MAKES: &[u8] = b"new object";

/// The method the front names the maker that runs no constructor, which `sharp/runtime` calls by this name.
const BARE: &[u8] = b"bare object";

/// The classes PHP itself declares to be thrown.
const THROWN_BY_PHP: [&[u8]; 30] = [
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
    b"DateException",
    b"DateMalformedStringException",
    b"DateInvalidTimeZoneException",
    b"DateMalformedIntervalStringException",
    b"DateMalformedPeriodStringException",
];

/// The tag of an object, as sharp/runtime writes it.
const OBJECT_TAG: u64 = 6;

/// A method the text can call, and the wrapper that takes its arguments as values of any type.
pub(super) struct Wrapper {
    pub class: Vec<u8>,
    pub method: Vec<u8>,
    /// The place of the method's function in the program.
    pub place: usize,
    /// Whether it takes its object first.
    pub instance: bool,
    /// Whether it makes an object, which has no object to take first.
    pub makes: bool,
    /// One for each count of arguments a call may give, the fewest first. The last takes them all.
    pub functions: Vec<Function>,
    /// What `sharp_arguments` reads a call's arguments by, for a method whose parameters are known.
    pub signature: Option<Vec<u8>>,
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
    let signatures: std::collections::BTreeMap<usize, &Vec<Taken>> = program
        .classes
        .iter()
        .flat_map(|class| class.signatures.iter().map(|(function, taken)| (function.0, taken)))
        .collect();
    let wrapper = |(place, function): (usize, &Function)| {
        let at = function.name.windows(2).position(|pair| pair == b"::")?;
        let taken = &function.locals[..function.parameters];
        let gives = function.returns.iter().all(|kind| casts(*kind) || *kind == Type::Object);
        // PHP's own exceptions take another as `?Throwable`, which the trampoline checks.
        let thrown = function.name[at + 2..] == *MAKES && THROWN_BY_PHP.contains(&&function.name[..at]);
        if function.asynchronous || !gives {
            return None;
        }
        let (class, method) = (&function.name[..at], &function.name[at + 2..]);
        // What makes a thrown object at one place in a file is called by no name.
        if method.len() > MAKES.len() && method.starts_with(MAKES) {
            return None;
        }
        // What makes an object is called by name with the constructor's arguments, so the wrapper makes the object.
        let makes = method == MAKES || method == BARE;
        let taken = if makes { &taken[1..] } else { taken };
        let signature = signatures.get(&place).copied();
        let parameters = signature.map_or(&[][..], Vec::as_slice);
        // The object a method is called on comes before its parameters.
        let first = taken.len().saturating_sub(parameters.len());
        let checked = |index: usize| parameters.get(index.checked_sub(first)?)?.object.as_ref();
        let converted = |index: usize| parameters.get(index.checked_sub(first)?)?.convert;
        // A parameter by reference takes a shared value, which `sharp_arguments` makes of any other.
        let shared = |index: usize| {
            let held = index.checked_sub(first).and_then(|at| parameters.get(at));

            held.is_some_and(|held| held.name.starts_with(b"&"))
        };
        let accepted = taken.iter().enumerate().all(|(index, kind)| {
            casts(*kind)
                || kind.is_maybe()
                || converted(index).is_some()
                || (*kind == Type::Object && (index == 0 || thrown || shared(index) || checked(index).is_some()))
        });
        if !accepted {
            return None;
        }
        let required = parameters.iter().rposition(|held| held.default.is_none()).map_or(0, |last| last + 1);
        let least = if signature.is_some() { first + required } else { taken.len() };
        let id =
            if makes { Some(ClassId(program.classes.iter().position(|held| held.spelled() == class)?)) } else { None };
        // A function that asks for its arguments, or the constructor `new` runs that does, is told the count given.
        let asks = |held: &Function| {
            let take = |statement: &Statement| {
                matches!(statement, Statement::Set(_, Expression::Runtime("sharp_arguments_take", ..)))
            };
            held.body.iter().any(take)
        };
        let constructs = |statement: &Statement| match statement {
            Statement::Evaluate(Expression::Call(called, _)) => program.functions.get(called.0).is_some_and(asks),
            _ => false,
        };
        let counts = asks(function) || (id.is_some() && function.body.iter().any(constructs));
        // A wrapper for each count of arguments a call may give, which passes the default of each it leaves out.
        // A call by name may give a parameter nothing and a later one a value.
        let signed = signature.is_some();
        let optional = |index: usize| {
            signed && index >= first && parameters.get(index - first).is_some_and(|held| held.default.is_some())
        };
        let gapped = |count: usize| (0..count.saturating_sub(1)).any(optional);
        let written = |count: usize| {
            let arguments = taken.iter().enumerate().filter_map(|(index, kind)| {
                if index >= count {
                    return parameters.get(index - first)?.default.clone();
                }
                let held = Expression::Local(Local(index));
                let value = if let Some(check) = checked(index) {
                    let (classes, name, told) = (check.classes.clone(), check.name.clone(), check.told.clone());
                    Expression::Instance(Box::new(held), classes, name, told)
                } else if let Some(convert) = converted(index) {
                    Expression::Call(convert, vec![held])
                } else if matches!(kind, Type::Mixed | Type::Object) {
                    held
                } else if kind.is_maybe() {
                    // A `T?` is there with what the value casts to, or null.
                    let there = match kind {
                        Type::MaybeInt => Type::Int,
                        Type::MaybeFloat => Type::Float,
                        _ => Type::Bool,
                    };
                    let there = Expression::Some(Box::new(Expression::Cast(there, Box::new(held.clone()))));
                    let null = Box::new(Expression::Null(*kind));

                    Expression::Conditional(Box::new(Expression::IsNull(Box::new(held))), null, Box::new(there))
                } else {
                    Expression::Cast(*kind, Box::new(held))
                };
                if index + 1 >= count || !optional(index) {
                    return Some(value);
                }
                let default = parameters.get(index - first)?.default.clone()?;
                let place = Expression::Int(i64::try_from(index - first).ok()?);
                let asked = vec![Expression::Local(Local(count)), place];
                let left = Expression::Runtime("sharp_arguments_left", Type::Bool, asked);

                Some(Expression::Conditional(Box::new(left), Box::new(default), Box::new(value)))
            });
            let arguments = arguments.collect();
            let body = if let Some(id) = id {
                let new = Expression::New(id, FunctionId(place), arguments);
                vec![Statement::Return(Some(boxed(Type::Object, new)))]
            } else {
                let call = Expression::Call(FunctionId(place), arguments);
                match function.returns {
                    Some(kind) => vec![Statement::Return(Some(boxed(kind, call)))],
                    None => vec![Statement::Evaluate(call), Statement::Return(Some(Expression::Null(Type::Mixed)))],
                }
            };
            let mut body = body;
            if counts {
                let passed = Expression::Int(count.saturating_sub(first) as i64);
                // A call by name says what it passed, which may be more than the parameters take.
                let told = if signed {
                    Expression::Runtime("sharp_arguments_give_named", Type::Bool, vec![passed])
                } else {
                    Expression::Runtime(
                        "sharp_arguments_give",
                        Type::Bool,
                        vec![passed, Expression::ArrayOf(Vec::new())],
                    )
                };
                body.insert(0, Statement::Evaluate(told));
            }
            if gapped(count) {
                let gaps = Expression::Runtime("sharp_arguments_gaps", Type::Int, Vec::new());
                body.insert(0, Statement::Set(Local(count), gaps));
            }
            let ending = if count == taken.len() { String::new() } else { format!("#{count}") };

            // What a check or a conversion reads is taken as a value of any type.
            let read = |index| checked(index).is_some() || converted(index).is_some();
            let locals = (0..count).map(|index| if read(index) { Type::Mixed } else { given(taken[index]) });
            let locals = locals.chain(gapped(count).then_some(Type::Int));

            Function {
                yields: None,
                name: [b"named.", function.name.as_slice(), ending.as_bytes()].concat(),
                parameters: count,
                locals: locals.collect(),
                returns: Some(Type::Mixed),
                asynchronous: false,
                body,
            }
        };
        let signature = signature.map(|parameters| {
            let written_name = if method == MAKES { b"__construct".as_slice() } else { method };
            // A function outside a class has no class to be written after.
            let separator: &[u8] = if class.is_empty() { b"" } else { b"::" };
            let mut lines = [class, separator, written_name].concat();
            for held in parameters {
                let mask = held.mask.map_or_else(String::new, |mask| mask.to_string());
                let optional = if held.default.is_some() { b"1" } else { b"0" };
                let line = [held.name.as_slice(), &held.written, mask.as_bytes(), optional].join(&b'\t');
                lines.push(b'\n');
                lines.extend(line);
            }

            lines
        });

        Some(Wrapper {
            class: class.to_vec(),
            method: method.to_vec(),
            place,
            instance: signature.is_some() && !makes && first == 1,
            makes,
            functions: (least..=taken.len()).map(written).collect(),
            signature,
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

    let words = held.properties.iter().enumerate().filter_map(|(at, property)| {
        let word = property.word?;
        let kind = program.functions.get(word.0)?.returns?;
        let value = Expression::Call(word, vec![Expression::Local(Local(0))]);

        Some((at, reader(held, at, boxed(kind, value))))
    });

    reads
        .map(|(at, kind)| {
            let object = Expression::Local(Local(0));
            let field = Expression::Field(Box::new(object), ClassId(class), at);
            let mut value = boxed(*kind, field);
            // A `string` or an object property that holds nothing yet is a null pointer, which says so here.
            if held.late.iter().any(|late| late.field == at) {
                let object = Box::new(Expression::Local(Local(0)));
                let set = Expression::IsWritten(object, ClassId(class), at);
                let nothing = Expression::Runtime("sharp_unwritten", Type::Mixed, Vec::new());
                value = Expression::Conditional(Box::new(set), Box::new(value), Box::new(nothing));
            }
            (at, reader(held, at, value))
        })
        .chain(words)
        .collect()
}

/// The function that gives what the class's property at the place holds.
fn reader(held: &Class, at: usize, value: Expression) -> Function {
    Function {
        yields: None,
        name: [b"read.", held.name.as_slice(), at.to_string().as_bytes()].concat(),
        parameters: 1,
        locals: vec![Type::Object],
        returns: Some(Type::Mixed),
        asynchronous: false,
        body: vec![Statement::Return(Some(value))],
    }
}

/// What writes a property of a class, the value given as one of any type, for the property at the place.
pub(super) fn writer(program: &Program, class: usize, at: usize) -> Option<Function> {
    let held = program.classes.get(class)?;
    if let Some(set) = held.properties.get(at).and_then(|property| property.set) {
        let call = Expression::Call(set, vec![Expression::Local(Local(0)), Expression::Local(Local(1))]);

        return Some(Function {
            yields: None,
            name: [b"write.", held.name.as_slice(), at.to_string().as_bytes()].concat(),
            parameters: 2,
            locals: vec![Type::Object, Type::Mixed],
            returns: Some(Type::Mixed),
            asynchronous: false,
            body: vec![Statement::Return(Some(call))],
        });
    }
    // A property no field holds, as an enum case's, is never written.
    let set = held.fields.get(at).map(|kind| {
        let value = Box::new(Expression::Local(Local(1)));
        let nullable = held.properties.get(at).is_some_and(|property| property.nullable);
        let value = if *kind == Type::Mixed {
            value
        } else if nullable && matches!(kind, Type::Text | Type::Object) {
            // A written null stays null, which a cast would make the empty string.
            let none = Box::new(Expression::IsNull(value.clone()));
            Box::new(Expression::Conditional(
                none,
                Box::new(Expression::Null(*kind)),
                Box::new(Expression::Cast(*kind, value)),
            ))
        } else {
            Box::new(Expression::Cast(*kind, value))
        };
        let object = Box::new(Expression::Local(Local(0)));

        Statement::Evaluate(Expression::SetField(object, ClassId(class), at, value))
    });
    let body = set.into_iter().chain([Statement::Return(Some(Expression::Null(Type::Mixed)))]).collect();

    Some(Function {
        yields: None,
        name: [b"write.", held.name.as_slice(), at.to_string().as_bytes()].concat(),
        parameters: 2,
        locals: vec![Type::Object, Type::Mixed],
        returns: Some(Type::Mixed),
        asynchronous: false,
        body,
    })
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
    wrappers: &[FunctionValue<'context>],
    signature: Option<(PointerValue<'context>, usize)>,
    taken: &[Type],
    makes: bool,
) -> Result<PointerValue<'context>, Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let integer = context.i64_type();
    let mixed = value_type(context, Type::Mixed);
    let table = [pointer.into(), pointer.into(), integer.into()];
    let function =
        module.add_function("called", mixed.into_struct_type().fn_type(&table, false), Some(Linkage::Internal));
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(function, "entry"));
    let mut arguments = function.get_nth_param(1).ok_or(Failure::new("a function has no parameter"))?;
    let mut count = function.get_nth_param(2).ok_or(Failure::new("a function has no parameter"))?.into_int_value();
    let total = integer.const_int(taken.len() as u64, false);
    let mut holds = total;
    if let Some((signature, first)) = signature {
        let reads = module.get_function("sharp_arguments").unwrap_or_else(|| {
            let five = [pointer.into(), pointer.into(), integer.into(), integer.into(), pointer.into()];
            module.add_function("sharp_arguments", integer.fn_type(&five, false), None)
        });
        let places = builder.build_array_alloca(mixed, total, "arguments")?;
        let first = integer.const_int(first as u64, false);
        let given = [signature.into(), arguments.into(), count.into(), first.into(), places.into()];
        let read = builder.build_call(reads, &given, "")?.try_as_basic_value().basic();
        holds = read.ok_or(Failure::new("a runtime function gives no value"))?.into_int_value();
        let throws = context.append_basic_block(function, "refused");
        let goes = context.append_basic_block(function, "read");
        let refused = builder.build_int_compare(IntPredicate::EQ, holds, integer.const_all_ones(), "")?;
        builder.build_conditional_branch(refused, throws, goes)?;
        builder.position_at_end(throws);
        builder.build_return(Some(&mixed.into_struct_type().const_zero()))?;
        builder.position_at_end(goes);
        arguments = places.into();
        count = total;
    }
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
        if makes {
            // A constructor has no object to take first: its first parameter holds an object, or null where it has none.
            let held = builder.build_select(is, word, integer.const_zero(), "")?.into_int_value();
            values.push(builder.build_int_to_ptr(held, pointer, "")?.into());
            continue;
        }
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
    let (all, fewer) = wrappers.split_last().ok_or(Failure::new("a method has no wrapper"))?;
    // Each wrapper takes as many values as it has parameters, and the last takes them all.
    let called = context.append_basic_block(function, "called");
    let takes_all = context.append_basic_block(function, "all");
    let cases: Vec<_> = fewer
        .iter()
        .map(|wrapper| {
            let count = integer.const_int(u64::from(wrapper.count_params()), false);

            (count, context.append_basic_block(function, "fewer"))
        })
        .collect();
    builder.build_switch(holds, takes_all, &cases)?;
    let mut results = Vec::new();
    for (wrapper, block) in fewer.iter().zip(cases.iter().map(|case| case.1)).chain([(all, takes_all)]) {
        builder.position_at_end(block);
        let values = values.get(..wrapper.count_params() as usize).ok_or(Failure::new("a wrapper takes too much"))?;
        let result = builder.build_call(*wrapper, values, "")?.try_as_basic_value().basic();
        results.push((result.ok_or(Failure::new("a function gives no result"))?, block));
        builder.build_unconditional_branch(called)?;
    }
    builder.position_at_end(called);
    let result = all.get_type().get_return_type().ok_or(Failure::new("a function gives no result"))?;
    let phi = builder.build_phi(result, "")?;
    for (result, block) in &results {
        phi.add_incoming(&[(result, *block)]);
    }
    let pair = phi.as_basic_value().into_struct_value();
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

/// The function the table calls in place of `plain` and `shared`, which take and give the same: `shared` while a
/// `parallel()` runs, whose threads count atomically, and `plain` otherwise.
pub(super) fn either<'context>(
    context: &'context Context,
    module: &Module<'context>,
    plain: PointerValue<'context>,
    shared: PointerValue<'context>,
) -> Result<PointerValue<'context>, Failure> {
    let of = |held: PointerValue<'context>| {
        let name = held.as_any_value_enum().into_function_value().get_name().to_owned();

        module.get_function(&name.to_string_lossy()).ok_or(Failure::new("a function is not in its module"))
    };
    let signature = of(plain)?.get_type();
    let function = module.add_function("either", signature, Some(Linkage::Internal));
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(function, "entry"));
    let asks = module.get_function("sharp_parallel_running").unwrap_or_else(|| {
        module.add_function("sharp_parallel_running", context.bool_type().fn_type(&[], false), None)
    });
    let running = builder.build_call(asks, &[], "")?.try_as_basic_value().basic();
    let running = running.ok_or(Failure::new("a runtime function gives no value"))?.into_int_value();
    let held = builder.build_select(running, shared, plain, "")?.into_pointer_value();
    let passed: Vec<_> = function.get_params().into_iter().map(Into::into).collect();
    let result = builder.build_indirect_call(signature, held, &passed, "")?.try_as_basic_value().basic();
    let result = result.ok_or(Failure::new("a function gives no result"))?;
    builder.build_return(Some(&result))?;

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
