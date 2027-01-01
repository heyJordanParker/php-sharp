//! Writes `async` methods as LLVM coroutines, and `await`, spec section 34, and methods with `yield` the same way.
//!
//! A call of an `async` method gives an `Async` object: the count and table of every object, the coroutine's frame,
//! whether it has run, what it threw, and the value it gave. The coroutine stops before its body, so the call runs
//! nothing. The `await` resumes it to its end and reads the object, and the object's release destroys the frame.
//!
//! Until it runs, the object also holds the counted values the call gave it, where the cycle collector visits them. The
//! object's release releases them, and not the coroutine: LLVM takes a slot it reads back to hold what it stored there,
//! and the collector writes over it.
//!
//! A method with `yield` gives the same object, which holds the value it stands at where an `Async` holds the value it
//! gave, and after it every local of the method, so the collector visits them while the body is paused. Closing the
//! body, as the object's release does, runs each `finally` around the `yield` it stands at, and releases its locals.
//! It runs once: the object holds no frame after.

use std::ffi::CStr;

use inkwell::AddressSpace;
use inkwell::IntPredicate;
use inkwell::attributes::Attribute;
use inkwell::attributes::AttributeLoc;
use inkwell::basic_block::BasicBlock;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::llvm_sys::core::LLVMBuildCall2;
use inkwell::llvm_sys::core::LLVMConstNull;
use inkwell::llvm_sys::core::LLVMGetIntrinsicDeclaration;
use inkwell::llvm_sys::core::LLVMGetModuleContext;
use inkwell::llvm_sys::core::LLVMGlobalGetValueType;
use inkwell::llvm_sys::core::LLVMLookupIntrinsicID;
use inkwell::llvm_sys::core::LLVMTokenTypeInContext;
use inkwell::llvm_sys::prelude::LLVMTypeRef;
use inkwell::llvm_sys::prelude::LLVMValueRef;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::types::AsTypeRef;
use inkwell::types::BasicType;
use inkwell::types::BasicTypeEnum;
use inkwell::types::StructType;
use inkwell::values::AsValueRef;
use inkwell::values::BasicValueEnum;
use inkwell::values::FunctionValue;
use inkwell::values::IntValue;
use inkwell::values::PointerValue;

use super::Failure;
use super::Scope;
use super::Writer;
use super::value_type;
use crate::mir::Exception;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Type;

/// The slots of an `Async` object, after its count and table. A `void` one has no [`VALUE`]. The values the call gave
/// follow the last slot. [`SOURCE`] holds the object a method with `yield` was made from, such as the `Iterable` of a
/// `List`, so a test of the `Iterable` can ask what it was made from.
const FRAME: u32 = 2;
const RAN: u32 = 3;
const THROWN: u32 = 4;
const SOURCE: u32 = 5;
const VALUE: u32 = 6;

/// What [`RAN`] holds of a method with `yield`: how far it was read, in its low two bits, and then these.
const AT_FIRST: u64 = 1;
const PAST_FIRST: u64 = 2;
const RUNNING: u64 = 4;

/// The coroutine being written.
#[derive(Clone, Copy)]
pub(super) struct Frame<'context> {
    gives: Option<Type>,
    object: PointerValue<'context>,
    layout: StructType<'context>,
    /// Where each return and each throw goes, with the object holding what it gave.
    finishes: BasicBlock<'context>,
    /// Frees the frame and then returns.
    frees: BasicBlock<'context>,
    /// Returns the object to the caller, or goes back to the code that resumed the coroutine.
    suspends: BasicBlock<'context>,
    /// The coroutine's `llvm.coro.id`.
    id: LLVMValueRef,
    handle: LLVMValueRef,
    /// Whether the method has a `yield`.
    generator: bool,
    /// What closes the body of a method with `yield`.
    close: Option<FunctionValue<'context>>,
}

impl Frame<'_> {
    pub(super) fn generates(&self) -> bool {
        self.generator
    }
}

fn layout<'context>(context: &'context Context, gives: Option<Type>, taken: &[Type]) -> StructType<'context> {
    let pointer = context.ptr_type(AddressSpace::default());
    let ran: BasicTypeEnum<'_> = context.i8_type().into();
    let mut slots = super::layouts::header(context).get_field_types();
    slots.extend([pointer.into(), ran, pointer.into(), pointer.into()]);
    slots.extend(gives.into_iter().chain(taken.iter().copied()).map(|kind| value_type(context, kind)));

    context.struct_type(&slots, false)
}

/// Marks `function` as a coroutine, which LLVM's passes split at each place it stops.
pub(super) fn mark(context: &Context, function: FunctionValue<'_>) {
    let kind = Attribute::get_named_enum_kind_id("presplitcoroutine");
    function.add_attribute(AttributeLoc::Function, context.create_enum_attribute(kind, 0));
}

/// Calls the intrinsic of the name, whose token values no safe call takes or gives.
fn intrinsic(
    builder: &Builder<'_>,
    module: &Module<'_>,
    name: &CStr,
    overloads: &mut [LLVMTypeRef],
    arguments: &mut [LLVMValueRef],
) -> Result<LLVMValueRef, Failure> {
    let count = u32::try_from(arguments.len()).map_err(|_| Failure::new("an intrinsic takes too many values"))?;
    // SAFETY: the name is that many bytes.
    let id = unsafe { LLVMLookupIntrinsicID(name.as_ptr(), name.count_bytes()) };
    let owner = module.as_mut_ptr();
    // SAFETY: the name is one of LLVM's intrinsics, and the overloads are the types it is declared for.
    let declared = unsafe { LLVMGetIntrinsicDeclaration(owner, id, overloads.as_mut_ptr(), overloads.len()) };
    // SAFETY: the declaration is a function of the module.
    let signature = unsafe { LLVMGlobalGetValueType(declared) };
    let writer = builder.as_mut_ptr();
    let (values, unnamed) = (arguments.as_mut_ptr(), c"".as_ptr());

    // SAFETY: the builder stands in a block of a function of the module, and `values` holds `count` of its values.
    Ok(unsafe { LLVMBuildCall2(writer, signature, declared, values, count, unnamed) })
}

/// The token `none`.
fn no_token(module: &Module<'_>) -> LLVMValueRef {
    let owner = module.as_mut_ptr();
    // SAFETY: the module lives while it is borrowed.
    let context = unsafe { LLVMGetModuleContext(owner) };
    // SAFETY: the context is the module's own.
    let token = unsafe { LLVMTokenTypeInContext(context) };

    // SAFETY: the type is one of the context's.
    unsafe { LLVMConstNull(token) }
}

impl<'context> Writer<'context, '_, '_> {
    /// Allocates the frame and the `Async` object of the coroutine, whose body gives a value of the type, or none.
    pub(super) fn coroutine(&self, gives: Option<Type>, taken: &[Type]) -> Result<Frame<'context>, Failure> {
        self.frame(gives, taken, false)
    }

    /// The frame and the object of a method with `yield` that gives values of the type, and holds `locals`.
    pub(super) fn generator(&self, gives: Type, locals: &[Type]) -> Result<Frame<'context>, Failure> {
        self.frame(Some(gives), locals, true)
    }

    /// Where a method with `yield` keeps its local `index`.
    pub(super) fn kept_local(&self, frame: Frame<'context>, index: usize) -> Result<PointerValue<'context>, Failure> {
        let index = u32::try_from(index).map_err(|_| Failure::new("a method has too many locals"))?;

        Ok(self.builder.build_struct_gep(frame.layout, frame.object, VALUE + 1 + index, "")?)
    }

    fn frame(&self, gives: Option<Type>, taken: &[Type], generator: bool) -> Result<Frame<'context>, Failure> {
        let integer = self.context.i64_type();
        let null = self.context.ptr_type(AddressSpace::default()).const_null().as_value_ref();
        let none = self.context.i32_type().const_zero().as_value_ref();
        let id = intrinsic(&self.builder, self.module, c"llvm.coro.id", &mut [], &mut [none, null, null, null])?;
        let mut sized = [integer.as_type_ref()];
        let size = intrinsic(&self.builder, self.module, c"llvm.coro.size", &mut sized, &mut [])?;
        // SAFETY: `llvm.coro.size.i64` gives an `i64`.
        let size = unsafe { IntValue::new(size) };
        let memory = self.room_for(size)?;
        let begin = c"llvm.coro.begin";
        let handle = intrinsic(&self.builder, self.module, begin, &mut [], &mut [id, memory.as_value_ref()])?;

        let layout = layout(self.context, gives, taken);
        let object = self.memory(layout)?;
        self.builder.build_store(object, integer.const_zero())?;
        let table = self.builder.build_struct_gep(layout, object, 1, "")?;
        let entries = match (generator, gives) {
            (true, Some(gives)) => self.table_of_generators(gives, taken)?,
            _ => self.table_of_asyncs(gives, taken)?,
        };
        self.builder.build_store(table, entries)?;
        let source = self.builder.build_struct_gep(layout, object, SOURCE, "")?;
        self.builder.build_store(source, self.context.ptr_type(AddressSpace::default()).const_null())?;
        let owner = self.side();
        let close =
            gives.and_then(|gives| self.module.get_function(&format!("close.generator.{owner}{gives:?}.{taken:?}")));
        let close = close.filter(|_| generator);
        let frame = self.builder.build_struct_gep(layout, object, FRAME, "")?;
        // SAFETY: `llvm.coro.begin` gives a pointer.
        self.builder.build_store(frame, unsafe { PointerValue::new(handle) })?;
        let (finishes, frees, suspends) = (self.block("finishes"), self.block("frees"), self.block("suspends"));

        Ok(Frame { gives, object, layout, finishes, frees, suspends, id, handle, generator, close })
    }

    /// Stops a method with `yield` before its body, which the first read runs. One nobody reads runs none of it, and
    /// releases what the call gave it.
    pub(super) fn wait_to_be_read(&self, frame: Frame<'context>) -> Result<(), Failure> {
        let (runs, closes) = (self.block("runs"), self.block("closes"));
        self.suspend(frame, false, runs, closes)?;
        self.builder.position_at_end(closes);
        self.release_locals()?;
        self.builder.build_unconditional_branch(frame.frees)?;
        self.builder.position_at_end(runs);

        Ok(())
    }

    /// Runs each `finally` around the `yield` a body being closed stands at, the innermost first. What one throws is
    /// kept for the program to take on, and the others still run.
    fn run_open_finally(&mut self) -> Result<(), Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let entry = self.function.get_first_basic_block().ok_or(Failure::new("a function has no block"))?;
        let slots = self.context.create_builder();
        match entry.get_first_instruction() {
            Some(first) => slots.position_before(&first),
            None => slots.position_at_end(entry),
        }
        let slot = slots.build_alloca(pointer, "closing")?;
        let scopes = std::mem::take(&mut self.scopes);
        self.closing = true;
        for scope in scopes.iter().rev() {
            let Scope::Try { finally, .. } = *scope else {
                continue;
            };
            if finally.is_empty() {
                continue;
            }
            let (throws, after) = (self.block("throws"), self.block("after"));
            self.scopes = vec![Scope::Try { handler: throws, thrown: slot, kept: self.kept.len(), finally: &[] }];
            if self.statements(finally)? {
                self.builder.build_unconditional_branch(after)?;
            }
            self.builder.position_at_end(throws);
            let raised = self.builder.build_load(pointer, slot, "")?;
            self.builder.build_call(self.runtime.pending_throw, &[raised.into()], "")?;
            self.builder.build_unconditional_branch(after)?;
            self.builder.position_at_end(after);
        }
        self.closing = false;
        self.scopes = scopes;

        Ok(())
    }

    fn state(
        &self,
        layout: StructType<'context>,
        object: PointerValue<'context>,
    ) -> Result<(PointerValue<'context>, IntValue<'context>), Failure> {
        let slot = self.builder.build_struct_gep(layout, object, RAN, "")?;
        let held = self.builder.build_load(self.context.i8_type(), slot, "")?.into_int_value();

        Ok((slot, held))
    }

    /// Whether any of the bits of the state is set.
    fn holds_bits(&self, held: IntValue<'context>, bits: u64) -> Result<IntValue<'context>, Failure> {
        let byte = self.context.i8_type();
        let masked = self.builder.build_and(held, byte.const_int(bits, false), "")?;

        Ok(self.builder.build_int_compare(IntPredicate::NE, masked, byte.const_zero(), "")?)
    }

    /// The object the local holds, its frame, and whether the body ran to its end.
    fn paused(
        &self,
        local: Local,
    ) -> Result<(PointerValue<'context>, BasicValueEnum<'context>, IntValue<'context>), Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let object = self.builder.build_load(pointer, self.locals[local.0], "")?.into_pointer_value();
        let frame = self.builder.build_struct_gep(layout(self.context, None, &[]), object, FRAME, "")?;
        let frame = self.builder.build_load(pointer, frame, "")?;
        let (held, after) = (self.block("held"), self.block("asked"));
        let before = self.current()?;
        let closed = self.builder.build_is_null(frame.into_pointer_value(), "")?;
        self.builder.build_conditional_branch(closed, after, held)?;
        self.builder.position_at_end(held);
        let done = intrinsic(&self.builder, self.module, c"llvm.coro.done", &mut [], &mut [frame.as_value_ref()])?;
        // SAFETY: `llvm.coro.done` gives an `i1`.
        let done = unsafe { IntValue::new(done) };
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let boolean = self.context.bool_type();
        let ran = self.builder.build_phi(boolean, "")?;
        ran.add_incoming(&[(&boolean.const_int(1, false), before), (&done, held)]);

        Ok((object, frame, ran.as_basic_value().into_int_value()))
    }

    pub(super) fn start_reading(&self, local: Local) -> Result<(), Failure> {
        let layout = layout(self.context, None, &[]);
        let (object, _, done) = self.paused(local)?;
        let (_, held) = self.state(layout, object)?;
        let fresh = self.builder.build_int_compare(IntPredicate::EQ, held, held.get_type().const_zero(), "")?;
        let (first, again, started) = (self.block("first"), self.block("again"), self.block("started"));
        self.builder.build_conditional_branch(fresh, first, again)?;
        self.builder.position_at_end(again);
        let running = self.holds_bits(held, RUNNING)?;
        self.throw_if(running, (Exception::InvalidOperation, "Cannot resume an already running generator"))?;
        self.throw_if(done, (Exception::InvalidOperation, "Cannot traverse an already closed generator"))?;
        let past = self.holds_bits(held, PAST_FIRST)?;
        self.throw_if(past, (Exception::InvalidOperation, "Cannot rewind a generator that was already run"))?;
        self.builder.build_unconditional_branch(started)?;
        self.builder.position_at_end(first);
        self.resume(local)?;
        self.builder.build_unconditional_branch(started)?;
        self.builder.position_at_end(started);

        Ok(())
    }

    pub(super) fn resume(&self, local: Local) -> Result<(), Failure> {
        let layout = layout(self.context, None, &[]);
        let (object, frame, done) = self.paused(local)?;
        let (runs, after) = (self.block("runs"), self.block("after"));
        self.builder.build_conditional_branch(done, after, runs)?;
        self.builder.position_at_end(runs);
        let (slot, held) = self.state(layout, object)?;
        let running = self.holds_bits(held, RUNNING)?;
        self.throw_if(running, (Exception::InvalidOperation, "Cannot resume an already running generator"))?;
        let byte = self.context.i8_type();
        let marked = self.builder.build_or(held, byte.const_int(RUNNING, false), "")?;
        self.builder.build_store(slot, marked)?;
        intrinsic(&self.builder, self.module, c"llvm.coro.resume", &mut [], &mut [frame.as_value_ref()])?;
        let fresh = self.builder.build_int_compare(IntPredicate::EQ, held, byte.const_zero(), "")?;
        let read =
            self.builder.build_select(fresh, byte.const_int(AT_FIRST, false), byte.const_int(PAST_FIRST, false), "")?;
        self.builder.build_store(slot, read)?;
        // What the body threw is thrown on at the loop that read it.
        let pointer = self.context.ptr_type(AddressSpace::default());
        let thrown = self.builder.build_struct_gep(layout, object, THROWN, "")?;
        let raised = self.builder.build_load(pointer, thrown, "")?.into_pointer_value();
        self.builder.build_store(thrown, pointer.const_null())?;
        self.rethrow(raised)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);

        Ok(())
    }

    pub(super) fn valid(&self, local: Local) -> Result<BasicValueEnum<'context>, Failure> {
        let (_, _, done) = self.paused(local)?;

        Ok(self.builder.build_not(done, "")?.into())
    }

    pub(super) fn current_value(&self, local: Local, kind: Type) -> Result<BasicValueEnum<'context>, Failure> {
        let (object, _, _) = self.paused(local)?;
        let slot = self.builder.build_struct_gep(layout(self.context, Some(kind), &[]), object, VALUE, "")?;
        let value = self.builder.build_load(value_type(self.context, kind), slot, "")?;
        self.retain(value)?;

        Ok(value)
    }

    /// What names the tables of this writer: a copy's count atomically, so they are its own.
    fn side(&self) -> &'static str {
        if self.shared { "shared." } else { "" }
    }

    /// The table of the objects of a method with `yield`. Its body releases its locals itself, as it ends or as the
    /// frame is destroyed.
    fn table_of_generators(&self, gives: Type, locals: &[Type]) -> Result<PointerValue<'context>, Failure> {
        let kind = format!("{}{gives:?}.{locals:?}", self.side());
        let name = format!("table.generator.{kind}");
        if let Some(table) = self.module.get_global(&name) {
            return Ok(table.as_pointer_value());
        }
        let pointer = self.context.ptr_type(AddressSpace::default());
        let nothing = self.context.void_type();
        let signature = nothing.fn_type(&[pointer.into()], false);
        let drop = self.module.add_function(&format!("drop.generator.{kind}"), signature, Some(Linkage::Internal));
        let builder = self.context.create_builder();
        builder.position_at_end(self.context.append_basic_block(drop, "entry"));
        let held = drop.get_nth_param(0).ok_or(Failure::new("a drop takes no object"))?.into_pointer_value();
        let layout = layout(self.context, Some(gives), locals);
        let close = self.module.add_function(&format!("close.generator.{kind}"), signature, Some(Linkage::Internal));
        let closing = self.context.create_builder();
        let entry = self.context.append_basic_block(close, "entry");
        let (runs, returns) =
            (self.context.append_basic_block(close, "runs"), self.context.append_basic_block(close, "returns"));
        closing.position_at_end(entry);
        let object = close.get_nth_param(0).ok_or(Failure::new("a close takes no object"))?.into_pointer_value();
        let slot = closing.build_struct_gep(layout, object, FRAME, "")?;
        let frame = closing.build_load(pointer, slot, "")?;
        let none = closing.build_is_null(frame.into_pointer_value(), "")?;
        closing.build_conditional_branch(none, returns, runs)?;
        closing.position_at_end(runs);
        closing.build_store(slot, pointer.const_null())?;
        intrinsic(&closing, self.module, c"llvm.coro.destroy", &mut [], &mut [frame.as_value_ref()])?;
        closing.build_unconditional_branch(returns)?;
        closing.position_at_end(returns);
        closing.build_return(None)?;
        builder.build_call(close, &[held.into()], "")?;
        if gives == Type::Mixed {
            let value = self.counting.held_by_any(&builder, layout, held, VALUE)?;
            builder.build_call(self.counting.release, &[value.into()], "")?;
        }
        let value = (gives.is_counted() && gives != Type::Mixed).then_some(VALUE);
        for slot in value.into_iter().chain([THROWN, SOURCE]) {
            let slot = builder.build_struct_gep(layout, held, slot, "")?;
            let owned = builder.build_load(pointer, slot, "")?;
            builder.build_call(self.counting.release, &[owned.into()], "")?;
        }
        let fields: Vec<Type> = [Type::Object, Type::Object, gives].into_iter().chain(locals.iter().copied()).collect();
        let visit = if fields[1..].iter().copied().any(Type::may_hold_objects) {
            builder.build_call(self.counting.forget, &[held.into()], "")?;
            self.counting.visit(&format!("generator.{kind}"), layout, THROWN, &fields)?
        } else {
            pointer.const_null()
        };
        self.counting.free(&builder, layout, held)?;
        builder.build_return(None)?;
        let none = pointer.const_null();
        let drop = drop.as_global_value().as_pointer_value();
        let entries = pointer.const_array(&[drop, visit, none, none, none, none, drop]);
        let table = self.module.add_global(entries.get_type(), None, &name);
        table.set_initializer(&entries);
        table.set_constant(true);
        table.set_linkage(Linkage::Private);

        Ok(table.as_pointer_value())
    }

    /// Stops the coroutine before its body, which the first `await` resumes. The counted values the call gave, which
    /// `given` names with the local of each, stay in the `Async` until then. The body owns them once it runs.
    pub(super) fn wait_to_run(
        &self,
        frame: Frame<'context>,
        given: &[(PointerValue<'context>, Type)],
    ) -> Result<(), Failure> {
        let first = VALUE + u32::from(frame.gives.is_some());
        let mut held = Vec::new();
        for (index, (local, kind)) in (first..).zip(given.iter().copied()) {
            let slot = self.builder.build_struct_gep(frame.layout, frame.object, index, "")?;
            let kind = value_type(self.context, kind);
            let value = self.builder.build_load(kind, local, "")?;
            self.builder.build_store(slot, value)?;
            held.push((slot, kind));
        }
        let runs = self.block("runs");
        self.suspend(frame, false, runs, frame.frees)?;
        self.builder.position_at_end(runs);
        for (slot, kind) in held {
            self.builder.build_store(slot, kind.const_zero())?;
        }

        Ok(())
    }

    fn suspend(
        &self,
        frame: Frame<'context>,
        last: bool,
        resumed: BasicBlock<'context>,
        destroyed: BasicBlock<'context>,
    ) -> Result<(), Failure> {
        let last = self.context.bool_type().const_int(u64::from(last), false).as_value_ref();
        let none = no_token(self.module);
        let state = intrinsic(&self.builder, self.module, c"llvm.coro.suspend", &mut [], &mut [none, last])?;
        // SAFETY: `llvm.coro.suspend` gives an `i8`.
        let state = unsafe { IntValue::new(state) };
        let byte = self.context.i8_type();
        let cases = [(byte.const_int(0, false), resumed), (byte.const_int(1, false), destroyed)];
        self.builder.build_switch(state, frame.suspends, &cases)?;

        Ok(())
    }

    /// Keeps what the body gave or threw in the `Async`, and goes to the coroutine's end.
    pub(super) fn finish(
        &self,
        frame: Frame<'context>,
        value: Option<BasicValueEnum<'context>>,
        thrown: Option<PointerValue<'context>>,
    ) -> Result<(), Failure> {
        if let Some(value) = value {
            let slot = self.builder.build_struct_gep(frame.layout, frame.object, VALUE, "")?;
            self.builder.build_store(slot, value)?;
        }
        if let Some(thrown) = thrown {
            let slot = self.builder.build_struct_gep(frame.layout, frame.object, THROWN, "")?;
            self.builder.build_store(slot, thrown)?;
        }
        self.builder.build_unconditional_branch(frame.finishes)?;

        Ok(())
    }

    /// Writes the blocks every return and throw of the coroutine ends in.
    pub(super) fn end_coroutine(&self, frame: Frame<'context>) -> Result<(), Failure> {
        self.builder.position_at_end(frame.finishes);
        let resumed = self.block("resumed");
        self.suspend(frame, true, resumed, frame.frees)?;
        self.builder.position_at_end(resumed);
        self.builder.build_unreachable()?;

        self.builder.position_at_end(frame.frees);
        let free = c"llvm.coro.free";
        let memory = intrinsic(&self.builder, self.module, free, &mut [], &mut [frame.id, frame.handle])?;
        // SAFETY: `llvm.coro.free` gives a pointer.
        let memory = unsafe { PointerValue::new(memory) };
        let mut sized = [self.context.i64_type().as_type_ref()];
        let size = intrinsic(&self.builder, self.module, c"llvm.coro.size", &mut sized, &mut [])?;
        // SAFETY: `llvm.coro.size.i64` gives an `i64`.
        let size = unsafe { IntValue::new(size) };
        self.builder.build_call(self.runtime.free, &[memory.into(), size.into()], "")?;
        self.builder.build_unconditional_branch(frame.suspends)?;

        self.builder.position_at_end(frame.suspends);
        let unwinds = self.context.bool_type().const_zero().as_value_ref();
        let none = no_token(self.module);
        intrinsic(&self.builder, self.module, c"llvm.coro.end", &mut [], &mut [frame.handle, unwinds, none])?;
        let nothing = self.context.ptr_type(AddressSpace::default()).const_null();
        self.pair(frame.object.into(), nothing)
    }

    /// The table of the `Async` objects of the type, whose one function destroys the frame and releases what the
    /// object holds.
    fn table_of_asyncs(&self, gives: Option<Type>, taken: &[Type]) -> Result<PointerValue<'context>, Failure> {
        let kind = format!("{}{gives:?}.{taken:?}", self.side());
        let name = format!("table.async.{kind}");
        if let Some(table) = self.module.get_global(&name) {
            return Ok(table.as_pointer_value());
        }
        let pointer = self.context.ptr_type(AddressSpace::default());
        let signature = self.context.void_type().fn_type(&[pointer.into()], false);
        let drop = self.module.add_function(&format!("drop.async.{kind}"), signature, Some(Linkage::Internal));
        let builder = self.context.create_builder();
        builder.position_at_end(self.context.append_basic_block(drop, "entry"));
        let held = drop.get_nth_param(0).ok_or(Failure::new("a drop takes no object"))?.into_pointer_value();
        let layout = layout(self.context, gives, taken);
        let frame = builder.build_struct_gep(layout, held, FRAME, "")?;
        let frame = builder.build_load(pointer, frame, "")?;
        let (runs, destroyed) =
            (self.context.append_basic_block(drop, "runs"), self.context.append_basic_block(drop, "destroyed"));
        let none = builder.build_is_null(frame.into_pointer_value(), "")?;
        builder.build_conditional_branch(none, destroyed, runs)?;
        builder.position_at_end(runs);
        intrinsic(&builder, self.module, c"llvm.coro.destroy", &mut [], &mut [frame.as_value_ref()])?;
        builder.build_unconditional_branch(destroyed)?;
        builder.position_at_end(destroyed);
        // A value of any type is two words, released as one below.
        let value = gives.filter(|kind| kind.is_counted() && *kind != Type::Mixed).map(|_| VALUE);
        let first = VALUE + u32::from(gives.is_some());
        if gives == Some(Type::Mixed) {
            let value = self.counting.held_by_any(&builder, layout, held, VALUE)?;
            builder.build_call(self.counting.release, &[value.into()], "")?;
        }
        for slot in value.into_iter().chain([THROWN]).chain((first..).take(taken.len())) {
            let slot = builder.build_struct_gep(layout, held, slot, "")?;
            let owned = builder.build_load(pointer, slot, "")?;
            builder.build_call(self.counting.release, &[owned.into()], "")?;
        }
        // What the call gave and what the body gave or threw follow one another, from what it threw.
        let fields: Vec<Type> =
            [Type::Object, Type::Object].into_iter().chain(gives).chain(taken.iter().copied()).collect();
        let mut held_types = gives.into_iter().chain(taken.iter().copied());
        let visit = if held_types.any(|kind| kind == Type::Mixed || kind.may_hold_objects()) {
            builder.build_call(self.counting.forget, &[held.into()], "")?;
            self.counting.visit(&format!("async.{kind}"), layout, THROWN, &fields)?
        } else {
            pointer.const_null()
        };
        self.counting.free(&builder, layout, held)?;
        builder.build_return(None)?;
        let none = pointer.const_null();
        let drop = drop.as_global_value().as_pointer_value();
        let entries = pointer.const_array(&[drop, visit, none, none, none, none, drop]);
        let table = self.module.add_global(entries.get_type(), None, &name);
        table.set_initializer(&entries);
        table.set_constant(true);
        table.set_linkage(Linkage::Private);

        Ok(table.as_pointer_value())
    }
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// `yield value;`: keeps the value in the object, and stops until the next read, or until the object's release.
    pub(super) fn yielded(&mut self, value: &'body Expression) -> Result<(), Failure> {
        let frame = self.coroutine.ok_or(Failure::new("a `yield` outside a method that gives values"))?;
        let value = self.value(value)?;
        let slot = self.builder.build_struct_gep(frame.layout, frame.object, VALUE, "")?;
        self.store(slot, value)?;
        self.stop(frame, &[])
    }

    /// Stops a method with `yield` until it is read on, or until its object's release, which then ends it here and lets
    /// go of what it `kept`.
    fn stop(&mut self, frame: Frame<'context>, kept: &[BasicValueEnum<'context>]) -> Result<(), Failure> {
        let open = self.scopes.iter().any(|scope| matches!(scope, Scope::Try { finally, .. } if !finally.is_empty()));
        if open {
            let close = frame.close.ok_or(Failure::new("a paused body has no close"))?;
            let close = close.as_global_value().as_pointer_value();
            self.builder.build_call(self.runtime.paused, &[frame.object.into(), close.into()], "")?;
        }
        let (resumed, closes) = (self.block("resumed"), self.block("closes"));
        self.suspend(frame, false, resumed, closes)?;
        self.builder.position_at_end(closes);
        for value in kept.iter().rev() {
            self.release(*value)?;
        }
        if open {
            self.builder.build_call(self.runtime.resumed, &[frame.object.into()], "")?;
            self.run_open_finally()?;
        }
        self.release_locals()?;
        self.builder.build_unconditional_branch(frame.frees)?;
        self.builder.position_at_end(resumed);
        if open {
            self.builder.build_call(self.runtime.resumed, &[frame.object.into()], "")?;
        }

        Ok(())
    }

    /// A `yield` of plain PHP in a module, where the body is a coroutine in place of a stack of its own: the runtime's
    /// function of the name a native program calls for it, which src/wasm/generator.rs of the runtime splits at the stop.
    pub(super) fn suspended(
        &mut self,
        symbol: &str,
        arguments: &'body [Expression],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let frame = self.coroutine.ok_or(Failure::new("a `yield` outside a body that gives values"))?;
        let pointer = self.context.ptr_type(AddressSpace::default());
        let nothing = self.context.void_type();
        let any = value_type(self.context, Type::Mixed);
        let mark = self.kept.len();
        let values = self.values(arguments)?;
        self.kept.truncate(mark);
        let mut slots = Vec::with_capacity(values.len());
        for value in values {
            slots.push(self.array(value.get_type(), &[value])?);
        }
        let function = |name: &str, signature| {
            self.module.get_function(name).unwrap_or_else(|| self.module.add_function(name, signature, None))
        };
        let (Some(&last), from) = (slots.last(), symbol == "sharp_suspend_from") else {
            return Err(Failure::new("a `yield` gives no value"));
        };
        if !from {
            let yields = function("sharp_body_yields", nothing.fn_type(&[pointer.into(); 2], false));
            let goes_on = function("sharp_body_goes_on", any.fn_type(&[], false));
            let key = if slots.len() > 1 { slots[0] } else { pointer.const_null() };
            self.builder.build_call(yields, &[key.into(), last.into()], "")?;
            self.stop(frame, &self.kept.clone())?;
            let sent = self.called(goes_on, &[])?;
            self.crossed()?;

            return Ok(sent);
        }
        let delegates = function("sharp_body_delegates", any.fn_type(&[pointer.into()], false));
        let next = function("sharp_body_delegate_next", self.context.bool_type().fn_type(&[pointer.into()], false));
        let end = function("sharp_body_delegate_end", any.fn_type(&[pointer.into()], false));
        let delegate = self.called(delegates, &[last.into()])?;
        self.crossed()?;
        self.keep(delegate);
        let slot = self.array(delegate.get_type(), &[delegate])?;
        let (asks, stops, ended) = (self.block("asks"), self.block("stops"), self.block("ended"));
        self.builder.build_unconditional_branch(asks)?;
        self.builder.position_at_end(asks);
        let more = self.called(next, &[slot.into()])?.into_int_value();
        self.crossed()?;
        self.builder.build_conditional_branch(more, stops, ended)?;
        self.builder.position_at_end(stops);
        self.stop(frame, &self.kept.clone())?;
        self.builder.build_unconditional_branch(asks)?;
        self.builder.position_at_end(ended);
        let returned = self.called(end, &[slot.into()])?;
        self.kept.truncate(mark);
        self.release(delegate)?;

        Ok(returned)
    }

    /// Runs the `Async` to its end, and gives its value once what it threw is thrown on. A call that pauses it pauses
    /// the call this one stands in.
    pub(super) fn awaited(
        &mut self,
        operand: &'body Expression,
        gives: Option<Type>,
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let object = self.value(operand)?.into_pointer_value();
        let mark = self.kept.len();
        self.keep(object.into());
        self.begin(object)?;
        let (runs, waits, ended) = (self.block("runs"), self.block("waits"), self.block("ended"));
        self.builder.build_unconditional_branch(runs)?;
        self.builder.position_at_end(runs);
        let done = self.poll(object)?;
        self.builder.build_conditional_branch(done, ended, waits)?;
        self.builder.position_at_end(waits);
        self.pause()?;
        self.builder.build_unconditional_branch(runs)?;
        self.builder.position_at_end(ended);
        self.kept.truncate(mark);
        let value = self.take(object, gives)?;
        self.release(object.into())?;
        self.rethrow(value.1)?;

        Ok(value.0)
    }

    /// Stops the running call until it is resumed. Code outside every `async` method sleeps instead, until the soonest
    /// time a paused call asked for, as does a `finally` of a call that is being stopped.
    fn pause(&mut self) -> Result<(), Failure> {
        let frame = self.coroutine.filter(|frame| !frame.generator && !self.closing);
        let Some(frame) = frame else {
            let nothing = self.context.void_type().fn_type(&[], false);
            let wait = self.module.get_function("sharp_wait");
            let wait = wait.unwrap_or_else(|| self.module.add_function("sharp_wait", nothing, None));
            self.builder.build_call(wait, &[], "")?;
            if !self.closing {
                // A web request that waited past `request-timeout` ends where it waits.
                self.end_if_timed_out()?;
            }

            return Ok(());
        };
        let (resumed, stopped) = (self.block("resumed"), self.block("stopped"));
        self.suspend(frame, false, resumed, stopped)?;
        // The frame is destroyed where it stands: each call it awaits stops first, then its own `finally` blocks run.
        self.builder.position_at_end(stopped);
        for value in self.kept.clone().into_iter().rev() {
            self.release(value)?;
        }
        self.run_open_finally()?;
        self.release_locals()?;
        self.builder.build_unconditional_branch(frame.frees)?;
        self.builder.position_at_end(resumed);

        Ok(())
    }

    pub(super) fn waited(&mut self, time: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let time = self.value(time)?;
        let boolean = self.context.bool_type();
        let asked = boolean.fn_type(&[self.context.i64_type().into()], false);
        let over = self.module.get_function("sharp_wait_over");
        let over = over.unwrap_or_else(|| self.module.add_function("sharp_wait_over", asked, None));
        let (asks, waits, ended) = (self.block("asks"), self.block("waits"), self.block("ended"));
        self.builder.build_unconditional_branch(asks)?;
        self.builder.position_at_end(asks);
        let answer = self.builder.build_call(over, &[time.into()], "")?.try_as_basic_value().basic();
        let answer = answer.ok_or(Failure::new("a wait gives no answer"))?.into_int_value();
        self.builder.build_conditional_branch(answer, ended, waits)?;
        self.builder.position_at_end(waits);
        self.pause()?;
        self.builder.build_unconditional_branch(asks)?;
        self.builder.position_at_end(ended);

        Ok(boolean.const_int(1, false).into())
    }

    pub(super) fn paused_for_any(&mut self) -> Result<BasicValueEnum<'context>, Failure> {
        self.pause()?;

        Ok(self.context.bool_type().const_int(1, false).into())
    }

    /// Marks the `Async` as running, once.
    fn begin(&self, object: PointerValue<'context>) -> Result<(), Failure> {
        let ran = self.builder.build_struct_gep(layout(self.context, None, &[]), object, RAN, "")?;
        let again = self.builder.build_load(self.context.i8_type(), ran, "")?.into_int_value();
        let again = self.builder.build_int_compare(IntPredicate::NE, again, again.get_type().const_zero(), "")?;
        let message = "An Async runs once, and this one has run or is running.";
        self.throw_if(again, (Exception::InvalidOperation, message))?;
        self.builder.build_store(ran, self.context.i8_type().const_int(1, false))?;

        Ok(())
    }

    /// Runs the begun `Async` to its next pause, unless it is at its end, and gives whether it is at its end now.
    fn poll(&self, object: PointerValue<'context>) -> Result<IntValue<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let frame = self.builder.build_struct_gep(layout(self.context, None, &[]), object, FRAME, "")?;
        let frame = self.builder.build_load(pointer, frame, "")?;
        let (runs, after) = (self.block("runs"), self.block("after"));
        let before = self.current()?;
        let done = self.done(frame)?;
        self.builder.build_conditional_branch(done, after, runs)?;
        self.builder.position_at_end(runs);
        intrinsic(&self.builder, self.module, c"llvm.coro.resume", &mut [], &mut [frame.as_value_ref()])?;
        let now = self.done(frame)?;
        let resumed = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let ended = self.builder.build_phi(self.context.bool_type(), "")?;
        ended.add_incoming(&[(&done, before), (&now, resumed)]);

        Ok(ended.as_basic_value().into_int_value())
    }

    /// Whether the coroutine of the frame is at its end.
    fn done(&self, frame: BasicValueEnum<'context>) -> Result<IntValue<'context>, Failure> {
        let done = intrinsic(&self.builder, self.module, c"llvm.coro.done", &mut [], &mut [frame.as_value_ref()])?;

        // SAFETY: `llvm.coro.done` gives an `i1`.
        Ok(unsafe { IntValue::new(done) })
    }

    /// The value the `Async` gave, and what it threw, each held for the caller.
    fn take(
        &self,
        object: PointerValue<'context>,
        gives: Option<Type>,
    ) -> Result<(Option<BasicValueEnum<'context>>, PointerValue<'context>), Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let layout = layout(self.context, gives, &[]);
        let thrown = self.builder.build_struct_gep(layout, object, THROWN, "")?;
        let thrown = self.builder.build_load(pointer, thrown, "")?.into_pointer_value();
        self.retain(thrown.into())?;
        let value = match gives {
            Some(kind) => {
                let slot = self.builder.build_struct_gep(layout, object, VALUE, "")?;
                let value = self.builder.build_load(value_type(self.context, kind), slot, "")?;
                self.retain(value)?;
                Some(value)
            }
            None => None,
        };

        Ok((value, thrown))
    }

    pub(super) fn begun(&mut self, operand: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let object = self.value(operand)?.into_pointer_value();
        self.begin(object)?;
        self.release(object.into())?;

        Ok(self.context.bool_type().const_int(1, false).into())
    }

    pub(super) fn polled(&mut self, operand: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let object = self.value(operand)?.into_pointer_value();
        let done = self.poll(object)?;
        self.release(object.into())?;

        Ok(done.into())
    }

    pub(super) fn failed(&mut self, operand: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let object = self.value(operand)?.into_pointer_value();
        let thrown = self.builder.build_struct_gep(layout(self.context, None, &[]), object, THROWN, "")?;
        let thrown = self.builder.build_load(pointer, thrown, "")?.into_pointer_value();
        let fine = self.builder.build_is_null(thrown, "")?;
        self.release(object.into())?;

        Ok(self.builder.build_not(fine, "")?.into())
    }

    pub(super) fn taken(
        &mut self,
        operand: &'body Expression,
        gives: Option<Type>,
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let object = self.value(operand)?.into_pointer_value();
        let (value, thrown) = self.take(object, gives)?;
        self.release(object.into())?;
        self.rethrow(thrown)?;

        Ok(value)
    }

    pub(super) fn cancelled(&mut self, operand: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let object = self.value(operand)?.into_pointer_value();
        let slot = self.builder.build_struct_gep(layout(self.context, None, &[]), object, FRAME, "")?;
        let frame = self.builder.build_load(pointer, slot, "")?;
        let (held, stops, after) = (self.block("held"), self.block("stops"), self.block("after"));
        let none = self.builder.build_is_null(frame.into_pointer_value(), "")?;
        self.builder.build_conditional_branch(none, after, held)?;
        self.builder.position_at_end(held);
        let done = self.done(frame)?;
        self.builder.build_conditional_branch(done, after, stops)?;
        self.builder.position_at_end(stops);
        self.builder.build_store(slot, pointer.const_null())?;
        intrinsic(&self.builder, self.module, c"llvm.coro.destroy", &mut [], &mut [frame.as_value_ref()])?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        self.release(object.into())?;

        Ok(self.context.bool_type().const_int(1, false).into())
    }

    /// The `Async` of `operand`, once it keeps the object of `source`.
    pub(super) fn kept_origin(
        &mut self,
        operand: &'body Expression,
        source: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let object = self.value(operand)?;
        let mark = self.kept.len();
        self.keep(object);
        let held = self.value(source)?;
        self.kept.truncate(mark);
        let slot =
            self.builder.build_struct_gep(layout(self.context, None, &[]), object.into_pointer_value(), SOURCE, "")?;
        self.store(slot, held)?;

        Ok(object)
    }

    /// The object the `Async` of `operand` keeps, or null.
    pub(super) fn origin(&mut self, operand: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let object = self.value(operand)?.into_pointer_value();
        let slot = self.builder.build_struct_gep(layout(self.context, None, &[]), object, SOURCE, "")?;
        let held = self.builder.build_load(pointer, slot, "")?;
        self.retain(held)?;
        self.release(object.into())?;

        Ok(held)
    }
}
