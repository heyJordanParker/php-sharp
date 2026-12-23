//! Writes a middle form program as one object file for this machine.

use std::path::Path;

use inkwell::AddressSpace;
use inkwell::FloatPredicate;
use inkwell::IntPredicate;
use inkwell::OptimizationLevel;
use inkwell::basic_block::BasicBlock;
use inkwell::builder::Builder;
use inkwell::builder::BuilderError;
use inkwell::context::Context;
use inkwell::intrinsics::Intrinsic;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::CodeModel;
use inkwell::targets::FileType;
use inkwell::targets::InitializationConfig;
use inkwell::targets::RelocMode;
use inkwell::targets::Target;
use inkwell::targets::TargetTriple;
use inkwell::types::BasicMetadataTypeEnum;
use inkwell::types::BasicType;
use inkwell::types::BasicTypeEnum;
use inkwell::types::StructType;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValueEnum;
use inkwell::values::FloatValue;
use inkwell::values::FunctionValue;
use inkwell::values::IntValue;
use inkwell::values::PointerValue;

use crate::link::MACOS;
use crate::mir::Binary;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Part;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;

/// Why a program can't be written: what LLVM refuses, or what the front end should not have written.
struct Failure(String);

impl Failure {
    fn new(message: &str) -> Self {
        Self(message.to_owned())
    }
}

impl From<BuilderError> for Failure {
    fn from(error: BuilderError) -> Self {
        Self(error.to_string())
    }
}

const OVERFLOW: &str = "OverflowException: the result is outside the range of `int`";
const DIVISION: &str = "DivisionByZeroError: division by zero";
const MEMORY: &str = "Error: the program is out of memory";
const SHIFT: &str = "OverflowException: a shift by a negative count";

/// Writes `program` to `object`, optimized at `-O2`. The object's `main` calls the program's and returns its exit code.
///
/// # Errors
///
/// Returns LLVM's message when it refuses the module or can't write the file.
pub fn write_object(program: &Program, object: &Path) -> Result<(), String> {
    Target::initialize_native(&InitializationConfig::default())?;
    // The executable runs on this macOS and each later one, or on any Linux, as musl is linked in whole.
    let triple = if cfg!(target_os = "macos") {
        let architecture = if cfg!(target_arch = "aarch64") { "arm64" } else { "x86_64" };

        TargetTriple::create(&format!("{architecture}-apple-macosx{MACOS}.0"))
    } else {
        TargetTriple::create(&format!("{}-unknown-linux-musl", std::env::consts::ARCH))
    };
    let target = Target::from_triple(&triple).map_err(|message| message.to_string())?;
    let level = OptimizationLevel::Default;
    let machine = target
        .create_target_machine(&triple, "generic", "", level, RelocMode::PIC, CodeModel::Default)
        .ok_or_else(|| format!("LLVM has no target machine for {triple}."))?;

    let context = Context::create();
    let module = context.create_module("program");
    module.set_triple(&triple);
    module.set_data_layout(&machine.get_target_data().get_data_layout());
    emit(&context, &module, program).map_err(|failure| failure.0)?;

    module.verify().map_err(|message| message.to_string())?;
    let passes = PassBuilderOptions::create();
    module.run_passes("default<O2>", &machine, passes).map_err(|message| message.to_string())?;
    machine.write_to_file(&module, FileType::Object, object).map_err(|message| message.to_string())
}

fn value_type(context: &Context, kind: Type) -> BasicTypeEnum<'_> {
    match kind {
        Type::Int => context.i64_type().into(),
        Type::Float => context.f64_type().into(),
        Type::Bool => context.bool_type().into(),
        Type::Object => context.ptr_type(AddressSpace::default()).into(),
    }
}

/// The functions of sharp/runtime a program calls.
#[derive(Clone, Copy)]
struct Runtime<'context> {
    write: FunctionValue<'context>,
    write_int: FunctionValue<'context>,
    end_line: FunctionValue<'context>,
    throw: FunctionValue<'context>,
    allocate: FunctionValue<'context>,
    free: FunctionValue<'context>,
}

fn emit<'context>(context: &'context Context, module: &Module<'context>, program: &Program) -> Result<(), Failure> {
    let integer = context.i64_type();
    let pointer = context.ptr_type(AddressSpace::default());
    let nothing = context.void_type();
    let text = [pointer.into(), integer.into()];
    let runtime = Runtime {
        write: module.add_function("sharp_console_write", nothing.fn_type(&text, false), None),
        write_int: module.add_function("sharp_console_write_int", nothing.fn_type(&[integer.into()], false), None),
        end_line: module.add_function("sharp_console_end_line", nothing.fn_type(&[], false), None),
        throw: module.add_function("sharp_throw", nothing.fn_type(&text, false), None),
        allocate: module.add_function("calloc", pointer.fn_type(&[integer.into(), integer.into()], false), None),
        free: module.add_function("free", nothing.fn_type(&[pointer.into()], false), None),
    };
    let counting = Counting::new(context, module, runtime)?;
    let mut classes = program
        .classes
        .iter()
        .map(|class| counting.class(&String::from_utf8_lossy(&class.name), &class.fields))
        .collect::<Result<Vec<_>, _>>()?;
    let functions: Vec<_> = program
        .functions
        .iter()
        .map(|function| {
            let name = String::from_utf8_lossy(&function.name);
            let parameters: Vec<BasicMetadataTypeEnum<'context>> =
                function.locals[..function.parameters].iter().map(|kind| value_type(context, *kind).into()).collect();
            let signature = match function.returns {
                Some(kind) => value_type(context, kind).fn_type(&parameters, false),
                None => nothing.fn_type(&parameters, false),
            };

            module.add_function(&name, signature, Some(Linkage::Internal))
        })
        .collect();
    // A class's table holds the function that frees an object, then the method of each interface slot.
    for (class, layout) in program.classes.iter().zip(&mut classes) {
        let mut entries = vec![layout.drop.as_global_value().as_pointer_value()];
        for method in &class.methods {
            entries.push(method.map_or_else(
                || pointer.const_null(),
                |method| functions[method.0].as_global_value().as_pointer_value(),
            ));
        }
        let table = pointer.const_array(&entries);
        let global = module.add_global(table.get_type(), None, "table");
        global.set_initializer(&table);
        global.set_constant(true);
        global.set_linkage(Linkage::Private);
        layout.table = global.as_pointer_value();
        // A case's object lives as long as the program, so its count starts where no release can end it.
        for values in &class.cases {
            let count = context.i64_type().const_int(1 << 62, false);
            let mut fields: Vec<BasicValueEnum<'context>> = vec![count.into(), layout.table.into()];
            fields.extend(
                values
                    .iter()
                    .map(|value| BasicValueEnum::from(context.i64_type().const_int(value.cast_unsigned(), false))),
            );
            let case = module.add_global(layout.object, None, "case");
            case.set_initializer(&layout.object.const_named_struct(&fields));
            case.set_linkage(Linkage::Private);
            layout.cases.push(case.as_pointer_value());
        }
    }
    for (function, value) in program.functions.iter().zip(&functions) {
        let writer = Writer {
            context,
            module,
            builder: context.create_builder(),
            function: *value,
            runtime,
            functions: &functions,
            counting: &counting,
            classes: &classes,
            objects: Vec::new(),
            locals: Vec::new(),
            loops: Vec::new(),
        };
        writer.write(function)?;
    }

    let status = context.i32_type();
    let main = module.add_function("main", status.fn_type(&[], false), None);
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(main, "entry"));
    let call = builder.build_call(functions[program.main.0], &[], "code")?;
    let code = match call.try_as_basic_value().basic() {
        Some(code) => builder.build_int_truncate(code.into_int_value(), status, "status")?,
        None => status.const_zero(),
    };
    builder.build_return(Some(&code))?;

    Ok(())
}

/// An object starts with its count and its class's table, whose first function frees it, then holds one slot for each field.
const HEADER: u32 = 2;

/// A class's objects.
struct Layout<'context> {
    object: StructType<'context>,
    fields: Vec<Type>,
    drop: FunctionValue<'context>,
    table: PointerValue<'context>,
    cases: Vec<PointerValue<'context>>,
}

/// The functions that count the holders of an object. Both take the null a slot holds before its first write.
struct Counting<'context, 'module> {
    context: &'context Context,
    module: &'module Module<'context>,
    retain: FunctionValue<'context>,
    release: FunctionValue<'context>,
    free: FunctionValue<'context>,
}

impl<'context, 'module> Counting<'context, 'module> {
    fn new(
        context: &'context Context,
        module: &'module Module<'context>,
        runtime: Runtime<'context>,
    ) -> Result<Self, Failure> {
        let pointer = context.ptr_type(AddressSpace::default());
        let integer = context.i64_type();
        let signature = context.void_type().fn_type(&[pointer.into()], false);
        let retain = module.add_function("retain", signature, Some(Linkage::Internal));
        let release = module.add_function("release", signature, Some(Linkage::Internal));
        let header = context.struct_type(&[integer.into(), pointer.into()], false);
        for (function, step) in [(retain, 1i64), (release, -1)] {
            let builder = context.create_builder();
            let entry = context.append_basic_block(function, "entry");
            let counts = context.append_basic_block(function, "counts");
            let done = context.append_basic_block(function, "done");
            builder.position_at_end(entry);
            let object = function.get_nth_param(0).ok_or(Failure::new("a count takes no object"))?.into_pointer_value();
            let missing = builder.build_is_null(object, "")?;
            builder.build_conditional_branch(missing, done, counts)?;
            builder.position_at_end(counts);
            let count = builder.build_load(integer, object, "")?.into_int_value();
            let count = builder.build_int_add(count, integer.const_int(step.cast_unsigned(), true), "")?;
            builder.build_store(object, count)?;
            if step < 0 {
                let dies = context.append_basic_block(function, "dies");
                let last = builder.build_int_compare(IntPredicate::EQ, count, integer.const_zero(), "")?;
                builder.build_conditional_branch(last, dies, done)?;
                builder.position_at_end(dies);
                let slot = builder.build_struct_gep(header, object, 1, "")?;
                let table = builder.build_load(pointer, slot, "")?.into_pointer_value();
                let drop = builder.build_load(pointer, table, "")?.into_pointer_value();
                builder.build_indirect_call(signature, drop, &[object.into()], "")?;
            }
            builder.build_unconditional_branch(done)?;
            builder.position_at_end(done);
            builder.build_return(None)?;
        }

        Ok(Self { context, module, retain, release, free: runtime.free })
    }

    /// The layout of a class's objects, and the function that releases its object fields and frees one.
    fn class(&self, name: &str, fields: &[Type]) -> Result<Layout<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let header = [self.context.i64_type().into(), pointer.into()];
        let slots: Vec<BasicTypeEnum<'context>> =
            header.into_iter().chain(fields.iter().map(|kind| value_type(self.context, *kind))).collect();
        let object = self.context.struct_type(&slots, false);
        let signature = self.context.void_type().fn_type(&[pointer.into()], false);
        let drop = self.module.add_function(&format!("drop.{name}"), signature, Some(Linkage::Internal));
        let builder = self.context.create_builder();
        builder.position_at_end(self.context.append_basic_block(drop, "entry"));
        let held = drop.get_nth_param(0).ok_or(Failure::new("a drop takes no object"))?.into_pointer_value();
        for (index, kind) in (HEADER..).zip(fields) {
            if *kind == Type::Object {
                let slot = builder.build_struct_gep(object, held, index, "")?;
                let field = builder.build_load(pointer, slot, "")?;
                builder.build_call(self.release, &[field.into()], "")?;
            }
        }
        builder.build_call(self.free, &[held.into()], "")?;
        builder.build_return(None)?;

        Ok(Layout { object, fields: fields.to_vec(), drop, table: pointer.const_null(), cases: Vec::new() })
    }
}

/// Writes one function's body.
struct Writer<'context, 'program> {
    context: &'context Context,
    module: &'program Module<'context>,
    builder: Builder<'context>,
    function: FunctionValue<'context>,
    runtime: Runtime<'context>,
    functions: &'program [FunctionValue<'context>],
    counting: &'program Counting<'context, 'program>,
    classes: &'program [Layout<'context>],
    /// The locals that hold an object, which each return releases.
    objects: Vec<PointerValue<'context>>,
    locals: Vec<PointerValue<'context>>,
    /// The block `continue` and `break` go to, of each loop around the statement being written.
    loops: Vec<(BasicBlock<'context>, BasicBlock<'context>)>,
}

impl<'context> Writer<'context, '_> {
    fn write(mut self, function: &Function) -> Result<(), Failure> {
        let entry = self.block("entry");
        self.builder.position_at_end(entry);
        for (index, kind) in function.locals.iter().enumerate() {
            let local = self.builder.build_alloca(value_type(self.context, *kind), "local")?;
            let parameter = self.function.get_nth_param(u32::try_from(index).unwrap_or(u32::MAX));
            if let Some(parameter) = parameter {
                self.builder.build_store(local, parameter)?;
            }
            if *kind == Type::Object {
                if parameter.is_none() {
                    let nothing = self.context.ptr_type(AddressSpace::default()).const_null();
                    self.builder.build_store(local, nothing)?;
                }
                self.objects.push(local);
            }
            self.locals.push(local);
        }
        if !self.statements(&function.body)? {
            return Ok(());
        }
        match function.returns {
            // The checker refuses a method that can end without a value, so no run reaches this.
            Some(_) => self.builder.build_unreachable()?,
            None => {
                self.release_locals()?;
                self.builder.build_return(None)?
            }
        };

        Ok(())
    }

    fn block(&self, name: &str) -> BasicBlock<'context> {
        self.context.append_basic_block(self.function, name)
    }

    fn current(&self) -> Result<BasicBlock<'context>, Failure> {
        self.builder.get_insert_block().ok_or(Failure::new("no block is being written"))
    }

    /// Writes each statement, and says whether the run goes on past the last one.
    fn statements(&mut self, statements: &[Statement]) -> Result<bool, Failure> {
        for statement in statements {
            if !self.statement(statement)? {
                return Ok(false);
            }
        }

        Ok(true)
    }

    fn statement(&mut self, statement: &Statement) -> Result<bool, Failure> {
        match statement {
            Statement::Set(local, value) => {
                let value = self.value(value)?;
                self.store(self.locals[local.0], value)?;
            }
            Statement::Evaluate(expression) => {
                if let Some(value) = self.expression(expression)? {
                    self.release(value)?;
                }
            }
            Statement::WriteLine(parts) => {
                // Each value is worked out before the line starts, so a throw writes no half line.
                let values = parts
                    .iter()
                    .map(|part| match part {
                        Part::Text(text) => Ok((None, Some(text))),
                        Part::Int(value) => Ok((Some(self.value(value)?), None)),
                    })
                    .collect::<Result<Vec<_>, Failure>>()?;
                for (value, text) in values {
                    if let Some(value) = value {
                        self.builder.build_call(self.runtime.write_int, &[value.into()], "")?;
                    }
                    if let Some(text) = text {
                        let arguments = self.text(text);
                        self.builder.build_call(self.runtime.write, &arguments, "")?;
                    }
                }
                self.builder.build_call(self.runtime.end_line, &[], "")?;
            }
            Statement::If { condition, then, otherwise } => {
                let condition = self.condition(condition)?;
                let (yes, no, after) = (self.block("then"), self.block("else"), self.block("after"));
                self.builder.build_conditional_branch(condition, yes, no)?;
                let mut goes_on = false;
                for (block, statements) in [(yes, then), (no, otherwise)] {
                    self.builder.position_at_end(block);
                    if self.statements(statements)? {
                        self.builder.build_unconditional_branch(after)?;
                        goes_on = true;
                    }
                }
                self.builder.position_at_end(after);
                if !goes_on {
                    self.builder.build_unreachable()?;
                    return Ok(false);
                }
            }
            Statement::Loop { condition, body, step, test_first } => {
                let (test, turn) = (self.block("test"), self.block("turn"));
                let (next, after) = (self.block("next"), self.block("after"));
                self.builder.build_unconditional_branch(if *test_first { test } else { turn })?;
                self.builder.position_at_end(test);
                let condition = self.condition(condition)?;
                self.builder.build_conditional_branch(condition, turn, after)?;
                self.builder.position_at_end(turn);
                self.loops.push((next, after));
                if self.statements(body)? {
                    self.builder.build_unconditional_branch(next)?;
                }
                self.loops.pop();
                self.builder.position_at_end(next);
                if self.statements(step)? {
                    self.builder.build_unconditional_branch(test)?;
                }
                self.builder.position_at_end(after);
            }
            Statement::Break | Statement::Continue => {
                // The front end refuses either outside a loop, as the checker does.
                if let Some((next, after)) = self.loops.last().copied() {
                    let target = if matches!(statement, Statement::Break) { after } else { next };
                    self.builder.build_unconditional_branch(target)?;
                    return Ok(false);
                }
            }
            Statement::Return(value) => {
                match value {
                    Some(value) => {
                        let value = self.value(value)?;
                        self.release_locals()?;
                        self.builder.build_return(Some(&value))?
                    }
                    None => {
                        self.release_locals()?;
                        self.builder.build_return(None)?
                    }
                };
                return Ok(false);
            }
        }

        Ok(true)
    }

    /// The pointer and length of `text`, as a constant of the object.
    fn text(&self, text: &[u8]) -> [BasicMetadataValueEnum<'context>; 2] {
        let bytes = self.context.const_string(text, false);
        let global = self.module.add_global(bytes.get_type(), None, "text");
        global.set_initializer(&bytes);
        global.set_constant(true);
        global.set_linkage(Linkage::Private);
        let length = self.context.i64_type().const_int(text.len() as u64, false);

        [global.as_pointer_value().into(), length.into()]
    }

    /// Throws `message`'s exception when `fails` holds.
    fn throw_if(&self, fails: IntValue<'context>, message: &str) -> Result<(), Failure> {
        let (throws, goes_on) = (self.block("throws"), self.block("goes_on"));
        self.builder.build_conditional_branch(fails, throws, goes_on)?;
        self.builder.position_at_end(throws);
        let arguments = self.text(message.as_bytes());
        self.builder.build_call(self.runtime.throw, &arguments, "")?;
        self.builder.build_unreachable()?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    /// The value of an expression that has one.
    fn value(&mut self, expression: &Expression) -> Result<BasicValueEnum<'context>, Failure> {
        // The checker refuses a `void` call where a value is read.
        self.expression(expression)?.ok_or(Failure::new("a `void` call has no value"))
    }

    fn condition(&mut self, expression: &Expression) -> Result<IntValue<'context>, Failure> {
        Ok(self.value(expression)?.into_int_value())
    }

    fn expression(&mut self, expression: &Expression) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let integer = self.context.i64_type();
        Ok(Some(match expression {
            Expression::Int(value) => integer.const_int(value.cast_unsigned(), true).into(),
            Expression::Float(value) => self.context.f64_type().const_float(*value).into(),
            Expression::Bool(value) => self.context.bool_type().const_int(u64::from(*value), false).into(),
            Expression::Local(local) => {
                let value = self.load(local.0)?;
                self.retain(value)?;
                value
            }
            Expression::Assign(local, value) => {
                let value = self.value(value)?;
                self.retain(value)?;
                self.store(self.locals[local.0], value)?;
                value
            }
            Expression::Replace(local, value) => {
                let held = self.load(local.0)?;
                let value = self.value(value)?;
                self.builder.build_store(self.locals[local.0], value)?;
                held
            }
            Expression::Invoke(slot, returns, arguments) => return self.invoke(*slot, *returns, arguments),
            Expression::New(class, constructor, arguments) => self.object(*class, constructor.0, arguments)?,
            Expression::Case(class, index) => {
                let case = self.classes[class.0].cases[*index];
                self.retain(case.into())?;
                case.into()
            }
            Expression::Copy(class, source) => self.copy(*class, source)?,
            Expression::Initialize(object, class, values) => {
                let object = self.value(object)?;
                for (index, value) in values {
                    let value = self.value(value)?;
                    let slot = self.slot(object.into_pointer_value(), *class, *index)?;
                    self.store(slot, value)?;
                }
                object
            }
            Expression::Field(object, class, index) => {
                let (object, slot, kind) = self.field(object, *class, *index)?;
                let value = self.builder.build_load(kind, slot, "")?;
                self.retain(value)?;
                self.release(object)?;
                value
            }
            Expression::SetField(object, class, index, value) => {
                let (object, slot, _) = self.field(object, *class, *index)?;
                let value = self.value(value)?;
                self.retain(value)?;
                self.store(slot, value)?;
                self.release(object)?;
                value
            }
            Expression::Unary(unary, operand) => {
                let operand = self.value(operand)?;
                match unary {
                    Unary::NegateInt => {
                        let zero = integer.const_zero();
                        self.checked("llvm.ssub.with.overflow", zero, operand.into_int_value())?.into()
                    }
                    Unary::NegateFloat => self.builder.build_float_neg(operand.into_float_value(), "")?.into(),
                    Unary::Not | Unary::BitwiseNot => self.builder.build_not(operand.into_int_value(), "")?.into(),
                }
            }
            Expression::Binary(operator, kind, lhs, rhs) => {
                let (lhs, rhs) = (self.value(lhs)?, self.value(rhs)?);
                match kind {
                    Type::Float => self.float(*operator, lhs.into_float_value(), rhs.into_float_value())?,
                    Type::Object => self.same(*operator, lhs, rhs)?,
                    Type::Int | Type::Bool => self.integer(*operator, lhs.into_int_value(), rhs.into_int_value())?,
                }
            }
            Expression::And(lhs, rhs) => self.either(lhs, rhs, true)?,
            Expression::Or(lhs, rhs) => self.either(lhs, rhs, false)?,
            Expression::Conditional(condition, then, otherwise) => {
                let condition = self.condition(condition)?;
                let (yes, no, after) = (self.block("then"), self.block("else"), self.block("after"));
                self.builder.build_conditional_branch(condition, yes, no)?;
                self.builder.position_at_end(yes);
                let first = self.value(then)?;
                let first_end = self.current()?;
                self.builder.build_unconditional_branch(after)?;
                self.builder.position_at_end(no);
                let second = self.value(otherwise)?;
                let second_end = self.current()?;
                self.builder.build_unconditional_branch(after)?;
                self.builder.position_at_end(after);
                let phi = self.builder.build_phi(first.get_type(), "")?;
                phi.add_incoming(&[(&first, first_end), (&second, second_end)]);
                phi.as_basic_value()
            }
            Expression::Call(id, arguments) => {
                let arguments = arguments.iter().map(|argument| Ok(self.value(argument)?.into())).collect::<Result<
                    Vec<BasicMetadataValueEnum<'context>>,
                    Failure,
                >>(
                )?;
                let call = self.builder.build_call(self.functions[id.0], &arguments, "")?;
                return Ok(call.try_as_basic_value().basic());
            }
            Expression::IntToFloat(value) => {
                let value = self.value(value)?.into_int_value();
                self.builder.build_signed_int_to_float(value, self.context.f64_type(), "")?.into()
            }
            Expression::FloatToInt(value) => {
                let value = self.value(value)?.into_float_value();
                let float = self.context.f64_type();
                // Neither NaN nor a value past the `int` range is at least -2^63 and below 2^63.
                let (lowest, past) = ((-2.0f64).powi(63), 2.0f64.powi(63));
                let low =
                    self.builder.build_float_compare(FloatPredicate::OGE, value, float.const_float(lowest), "")?;
                let high = self.builder.build_float_compare(FloatPredicate::OLT, value, float.const_float(past), "")?;
                let held = self.builder.build_and(low, high, "")?;
                let fails = self.builder.build_not(held, "")?;
                self.throw_if(fails, OVERFLOW)?;
                self.builder.build_float_to_signed_int(value, integer, "")?.into()
            }
        }))
    }

    fn retain(&self, value: BasicValueEnum<'context>) -> Result<(), Failure> {
        // The only values that are pointers are objects.
        if value.is_pointer_value() {
            self.builder.build_call(self.counting.retain, &[value.into()], "")?;
        }

        Ok(())
    }

    fn release(&self, value: BasicValueEnum<'context>) -> Result<(), Failure> {
        if value.is_pointer_value() {
            self.builder.build_call(self.counting.release, &[value.into()], "")?;
        }

        Ok(())
    }

    /// Writes `value`, whose holder the slot becomes, and releases the object the slot held.
    fn store(&self, slot: PointerValue<'context>, value: BasicValueEnum<'context>) -> Result<(), Failure> {
        let held =
            if value.is_pointer_value() { Some(self.builder.build_load(value.get_type(), slot, "")?) } else { None };
        self.builder.build_store(slot, value)?;
        if let Some(held) = held {
            self.release(held)?;
        }

        Ok(())
    }

    fn release_locals(&self) -> Result<(), Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        for local in &self.objects {
            let held = self.builder.build_load(pointer, *local, "")?;
            self.release(held)?;
        }

        Ok(())
    }

    /// Whether two references are, or are not, one object.
    fn same(
        &self,
        operator: Binary,
        lhs: BasicValueEnum<'context>,
        rhs: BasicValueEnum<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let predicate = match operator {
            Binary::Equal => IntPredicate::EQ,
            Binary::NotEqual => IntPredicate::NE,
            _ => return Err(Failure::new("an operator on two objects")),
        };
        let same = self.builder.build_int_compare(predicate, lhs.into_pointer_value(), rhs.into_pointer_value(), "")?;
        self.release(lhs)?;
        self.release(rhs)?;

        Ok(same.into())
    }

    /// A new object of the class, with one holder and every field zero.
    fn allocate(&self, class: ClassId) -> Result<PointerValue<'context>, Failure> {
        let integer = self.context.i64_type();
        let layout = &self.classes[class.0];
        let size = layout.object.size_of().ok_or(Failure::new("a class has no size"))?;
        let (table, header) = (layout.table, layout.object);
        let object = self
            .builder
            .build_call(self.runtime.allocate, &[integer.const_int(1, false).into(), size.into()], "")?
            .try_as_basic_value()
            .unwrap_basic()
            .into_pointer_value();
        let missing = self.builder.build_is_null(object, "")?;
        self.throw_if(missing, MEMORY)?;
        self.builder.build_store(object, integer.const_int(1, false))?;
        let slot = self.builder.build_struct_gep(header, object, 1, "")?;
        self.builder.build_store(slot, table)?;

        Ok(object)
    }

    fn copy(&mut self, class: ClassId, source: &Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let source = self.value(source)?.into_pointer_value();
        let copy = self.allocate(class)?;
        for (index, kind) in self.classes[class.0].fields.clone().into_iter().enumerate() {
            let from = self.slot(source, class, index)?;
            let value = self.builder.build_load(value_type(self.context, kind), from, "")?;
            self.retain(value)?;
            let to = self.slot(copy, class, index)?;
            self.builder.build_store(to, value)?;
        }
        self.release(source.into())?;

        Ok(copy.into())
    }

    fn slot(
        &self,
        object: PointerValue<'context>,
        class: ClassId,
        index: usize,
    ) -> Result<PointerValue<'context>, Failure> {
        let position = HEADER + u32::try_from(index).map_err(|_| Failure::new("a class has too many fields"))?;

        Ok(self.builder.build_struct_gep(self.classes[class.0].object, object, position, "")?)
    }

    /// A new object, with one holder, once its constructor ran.
    fn object(
        &mut self,
        class: ClassId,
        constructor: usize,
        arguments: &[Expression],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let object = self.allocate(class)?;
        // The constructor holds the object too, and releases it when it returns.
        self.retain(object.into())?;
        let mut values: Vec<BasicMetadataValueEnum<'context>> = vec![object.into()];
        for argument in arguments {
            values.push(self.value(argument)?.into());
        }
        self.builder.build_call(self.functions[constructor], &values, "")?;

        Ok(object.into())
    }

    fn invoke(
        &mut self,
        slot: usize,
        returns: Option<Type>,
        arguments: &[Expression],
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let values = arguments.iter().map(|argument| self.value(argument)).collect::<Result<Vec<_>, _>>()?;
        let object = values.first().ok_or(Failure::new("a call of an interface method takes no object"))?;
        let header = self.context.struct_type(&[self.context.i64_type().into(), pointer.into()], false);
        let held = self.builder.build_struct_gep(header, object.into_pointer_value(), 1, "")?;
        let table = self.builder.build_load(pointer, held, "")?.into_pointer_value();
        // The table's first entry frees an object, so the slots start after it.
        let position = self.context.i64_type().const_int(slot as u64 + 1, false);
        // SAFETY: every class's table holds an entry for each slot, and the front end numbers no other.
        let entry = unsafe { self.builder.build_gep(pointer, table, &[position], "")? };
        let method = self.builder.build_load(pointer, entry, "")?.into_pointer_value();
        let parameters: Vec<BasicMetadataTypeEnum<'context>> =
            values.iter().map(|value| value.get_type().into()).collect();
        let signature = match returns {
            Some(kind) => value_type(self.context, kind).fn_type(&parameters, false),
            None => self.context.void_type().fn_type(&parameters, false),
        };
        let values: Vec<BasicMetadataValueEnum<'context>> = values.iter().map(|value| (*value).into()).collect();
        let call = self.builder.build_indirect_call(signature, method, &values, "")?;

        Ok(call.try_as_basic_value().basic())
    }

    /// The object, the slot of its field, and the field's type.
    fn field(
        &mut self,
        object: &Expression,
        class: ClassId,
        index: usize,
    ) -> Result<(BasicValueEnum<'context>, PointerValue<'context>, BasicTypeEnum<'context>), Failure> {
        let object = self.value(object)?;
        let kind = value_type(self.context, self.classes[class.0].fields[index]);
        let slot = self.slot(object.into_pointer_value(), class, index)?;

        Ok((object, slot, kind))
    }

    fn load(&self, local: usize) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.locals[local];
        let kind: BasicTypeEnum<'context> = pointer
            .as_instruction()
            .and_then(|alloca| alloca.get_allocated_type().ok())
            .ok_or(Failure::new("a local is no alloca"))?;

        Ok(self.builder.build_load(kind, pointer, "")?)
    }

    /// `&&` when `and` holds, or else `||`: the right side runs only when the left one doesn't decide.
    fn either(&mut self, lhs: &Expression, rhs: &Expression, and: bool) -> Result<BasicValueEnum<'context>, Failure> {
        let left = self.condition(lhs)?;
        let left_end = self.current()?;
        let (right, after) = (self.block("right"), self.block("after"));
        let (yes, no) = if and { (right, after) } else { (after, right) };
        self.builder.build_conditional_branch(left, yes, no)?;
        self.builder.position_at_end(right);
        let second = self.condition(rhs)?;
        let right_end = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let phi = self.builder.build_phi(self.context.bool_type(), "")?;
        phi.add_incoming(&[(&left, left_end), (&second, right_end)]);

        Ok(phi.as_basic_value())
    }

    /// The result of an overflow intrinsic such as `llvm.sadd.with.overflow`, which throws when it overflows.
    fn checked(
        &self,
        intrinsic: &str,
        lhs: IntValue<'context>,
        rhs: IntValue<'context>,
    ) -> Result<IntValue<'context>, Failure> {
        let declared = Intrinsic::find(intrinsic)
            .and_then(|found| found.get_declaration(self.module, &[self.context.i64_type().into()]))
            .ok_or(Failure::new("LLVM lacks an overflow intrinsic"))?;
        let pair = self
            .builder
            .build_call(declared, &[lhs.into(), rhs.into()], "")?
            .try_as_basic_value()
            .unwrap_basic()
            .into_struct_value();
        let value = self.builder.build_extract_value(pair, 0, "")?.into_int_value();
        let overflowed = self.builder.build_extract_value(pair, 1, "")?.into_int_value();
        self.throw_if(overflowed, OVERFLOW)?;

        Ok(value)
    }

    fn integer(
        &self,
        operator: Binary,
        lhs: IntValue<'context>,
        rhs: IntValue<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let integer = lhs.get_type();
        let compare = |predicate| self.builder.build_int_compare(predicate, lhs, rhs, "");
        Ok(match operator {
            Binary::Add => self.checked("llvm.sadd.with.overflow", lhs, rhs)?,
            Binary::Subtract => self.checked("llvm.ssub.with.overflow", lhs, rhs)?,
            Binary::Multiply => self.checked("llvm.smul.with.overflow", lhs, rhs)?,
            Binary::Divide => {
                self.throw_if(
                    self.builder.build_int_compare(IntPredicate::EQ, rhs, integer.const_zero(), "")?,
                    DIVISION,
                )?;
                let smallest = integer.const_int(i64::MIN.cast_unsigned(), true);
                let by_minus_one =
                    self.builder.build_int_compare(IntPredicate::EQ, rhs, integer.const_all_ones(), "")?;
                let from_smallest = self.builder.build_int_compare(IntPredicate::EQ, lhs, smallest, "")?;
                self.throw_if(self.builder.build_and(by_minus_one, from_smallest, "")?, OVERFLOW)?;
                self.builder.build_int_signed_div(lhs, rhs, "")?
            }
            Binary::Remainder => {
                self.throw_if(
                    self.builder.build_int_compare(IntPredicate::EQ, rhs, integer.const_zero(), "")?,
                    DIVISION,
                )?;
                // Every number leaves 0 by -1, and LLVM's remainder of the smallest `int` by -1 is undefined.
                let by_minus_one =
                    self.builder.build_int_compare(IntPredicate::EQ, rhs, integer.const_all_ones(), "")?;
                let divisor =
                    self.builder.build_select(by_minus_one, integer.const_int(1, false), rhs, "")?.into_int_value();
                self.builder.build_int_signed_rem(lhs, divisor, "")?
            }
            Binary::BitwiseAnd => self.builder.build_and(lhs, rhs, "")?,
            Binary::BitwiseOr => self.builder.build_or(lhs, rhs, "")?,
            Binary::BitwiseXor => self.builder.build_xor(lhs, rhs, "")?,
            Binary::ShiftLeft | Binary::ShiftRight => return self.shift(operator, lhs, rhs),
            Binary::Equal => compare(IntPredicate::EQ)?,
            Binary::NotEqual => compare(IntPredicate::NE)?,
            Binary::Less => compare(IntPredicate::SLT)?,
            Binary::LessOrEqual => compare(IntPredicate::SLE)?,
            Binary::Greater => compare(IntPredicate::SGT)?,
            Binary::GreaterOrEqual => compare(IntPredicate::SGE)?,
        }
        .into())
    }

    /// A shift drops the bits it shifts out, so one of 64 or more leaves only the sign, or nothing.
    fn shift(
        &self,
        operator: Binary,
        lhs: IntValue<'context>,
        count: IntValue<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let integer = lhs.get_type();
        let negative = self.builder.build_int_compare(IntPredicate::SLT, count, integer.const_zero(), "")?;
        self.throw_if(negative, SHIFT)?;
        let past = self.builder.build_int_compare(IntPredicate::SGT, count, integer.const_int(63, false), "")?;
        let last = integer.const_int(63, false);
        let count = self.builder.build_select(past, last, count, "")?.into_int_value();
        if operator == Binary::ShiftRight {
            return Ok(self.builder.build_right_shift(lhs, count, true, "")?.into());
        }
        let shifted = self.builder.build_left_shift(lhs, count, "")?;

        Ok(self.builder.build_select(past, integer.const_zero(), shifted, "")?)
    }

    fn float(
        &self,
        operator: Binary,
        lhs: FloatValue<'context>,
        rhs: FloatValue<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let compare = |predicate| self.builder.build_float_compare(predicate, lhs, rhs, "");
        Ok(match operator {
            Binary::Add => self.builder.build_float_add(lhs, rhs, "")?.into(),
            Binary::Subtract => self.builder.build_float_sub(lhs, rhs, "")?.into(),
            Binary::Multiply => self.builder.build_float_mul(lhs, rhs, "")?.into(),
            Binary::Divide => {
                let zero = self.context.f64_type().const_zero();
                self.throw_if(self.builder.build_float_compare(FloatPredicate::OEQ, rhs, zero, "")?, DIVISION)?;
                self.builder.build_float_div(lhs, rhs, "")?.into()
            }
            Binary::Equal => compare(FloatPredicate::OEQ)?.into(),
            Binary::NotEqual => compare(FloatPredicate::UNE)?.into(),
            Binary::Less => compare(FloatPredicate::OLT)?.into(),
            Binary::LessOrEqual => compare(FloatPredicate::OLE)?.into(),
            Binary::Greater => compare(FloatPredicate::OGT)?.into(),
            Binary::GreaterOrEqual => compare(FloatPredicate::OGE)?.into(),
            // The front end writes no other operator on two floats.
            _ => return Err(Failure::new("an operator that takes two `int`s")),
        })
    }
}
