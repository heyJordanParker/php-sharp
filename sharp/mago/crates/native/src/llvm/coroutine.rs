//! Writes `async` methods as LLVM coroutines, and `await`, spec section 34.
//!
//! A call of an `async` method gives an `Async` object: the count and table of every object, the coroutine's frame,
//! whether it has run, what it threw, and the value it gave. The coroutine stops before its body, so the call runs
//! nothing. The `await` resumes it to its end and reads the object, and the object's release destroys the frame.
//!
//! Until it runs, the object also holds the counted values the call gave it, where the cycle collector visits them. The
//! object's release releases them, and not the coroutine: LLVM takes a slot it reads back to hold what it stored there,
//! and the collector writes over it.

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
use inkwell::types::BasicTypeEnum;
use inkwell::types::StructType;
use inkwell::values::AsValueRef;
use inkwell::values::BasicValueEnum;
use inkwell::values::FunctionValue;
use inkwell::values::IntValue;
use inkwell::values::PointerValue;

use super::Failure;
use super::Writer;
use super::value_type;
use crate::mir::Exception;
use crate::mir::Expression;
use crate::mir::Type;

/// The slots of an `Async` object, after its count and table. A `void` one has no [`VALUE`]. The values the call gave
/// follow the last slot.
const FRAME: u32 = 2;
const RAN: u32 = 3;
const THROWN: u32 = 4;
const VALUE: u32 = 5;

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
}

fn layout<'context>(context: &'context Context, gives: Option<Type>, taken: &[Type]) -> StructType<'context> {
    let pointer = context.ptr_type(AddressSpace::default());
    let (count, ran) = (context.i64_type().into(), context.bool_type().into());
    let mut slots: Vec<BasicTypeEnum<'_>> = vec![count, pointer.into(), pointer.into(), ran, pointer.into()];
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
        let integer = self.context.i64_type();
        let null = self.context.ptr_type(AddressSpace::default()).const_null().as_value_ref();
        let none = self.context.i32_type().const_zero().as_value_ref();
        let id = intrinsic(&self.builder, self.module, c"llvm.coro.id", &mut [], &mut [none, null, null, null])?;
        let mut sized = [integer.as_type_ref()];
        let size = intrinsic(&self.builder, self.module, c"llvm.coro.size", &mut sized, &mut [])?;
        // SAFETY: `llvm.coro.size.i64` gives an `i64`.
        let size = unsafe { IntValue::new(size) };
        let memory = self.memory(size)?;
        let begin = c"llvm.coro.begin";
        let handle = intrinsic(&self.builder, self.module, begin, &mut [], &mut [id, memory.as_value_ref()])?;

        let layout = layout(self.context, gives, taken);
        let size = layout.size_of().ok_or(Failure::new("an `Async` has no size"))?;
        let object = self.memory(size)?;
        self.builder.build_store(object, integer.const_int(1, false))?;
        let table = self.builder.build_struct_gep(layout, object, 1, "")?;
        self.builder.build_store(table, self.table_of_asyncs(gives, taken)?)?;
        let frame = self.builder.build_struct_gep(layout, object, FRAME, "")?;
        // SAFETY: `llvm.coro.begin` gives a pointer.
        self.builder.build_store(frame, unsafe { PointerValue::new(handle) })?;
        let (finishes, frees, suspends) = (self.block("finishes"), self.block("frees"), self.block("suspends"));

        Ok(Frame { gives, object, layout, finishes, frees, suspends, id, handle })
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
        self.builder.build_call(self.runtime.free, &[memory.into()], "")?;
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
        let kind = format!("{gives:?}.{taken:?}");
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
        intrinsic(&builder, self.module, c"llvm.coro.destroy", &mut [], &mut [frame.as_value_ref()])?;
        let value = gives.filter(|kind| kind.is_counted()).map(|_| VALUE);
        let first = VALUE + u32::from(gives.is_some());
        for slot in value.into_iter().chain([THROWN]).chain((first..).take(taken.len())) {
            let slot = builder.build_struct_gep(layout, held, slot, "")?;
            let owned = builder.build_load(pointer, slot, "")?;
            builder.build_call(self.counting.release, &[owned.into()], "")?;
        }
        // What the call gave and what the body gave or threw follow one another, from what it threw.
        let fields: Vec<Type> = std::iter::once(Type::Object).chain(gives).chain(taken.iter().copied()).collect();
        let visit = if gives.into_iter().chain(taken.iter().copied()).any(Type::may_hold_objects) {
            builder.build_call(self.counting.forget, &[held.into()], "")?;
            self.counting.visit(&format!("async.{kind}"), layout, THROWN, &fields)?
        } else {
            pointer.const_null()
        };
        builder.build_call(self.counting.free, &[held.into()], "")?;
        builder.build_return(None)?;
        let entries = pointer.const_array(&[drop.as_global_value().as_pointer_value(), visit, pointer.const_null()]);
        let table = self.module.add_global(entries.get_type(), None, &name);
        table.set_initializer(&entries);
        table.set_constant(true);
        table.set_linkage(Linkage::Private);

        Ok(table.as_pointer_value())
    }
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// Runs the `Async` to its end, and gives its value once what it threw is thrown on.
    pub(super) fn awaited(
        &mut self,
        operand: &'body Expression,
        gives: Option<Type>,
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let layout = layout(self.context, gives, &[]);
        let object = self.value(operand)?.into_pointer_value();
        let mark = self.kept.len();
        self.keep(object.into());
        let ran = self.builder.build_struct_gep(layout, object, RAN, "")?;
        let again = self.builder.build_load(self.context.bool_type(), ran, "")?.into_int_value();
        let again = self.builder.build_int_compare(IntPredicate::NE, again, again.get_type().const_zero(), "")?;
        let message = "An Async runs once, and this one has run or is running.";
        self.throw_if(again, (Exception::InvalidOperation, message))?;
        self.builder.build_store(ran, self.context.bool_type().const_int(1, false))?;
        let frame = self.builder.build_struct_gep(layout, object, FRAME, "")?;
        let frame = self.builder.build_load(pointer, frame, "")?;
        intrinsic(&self.builder, self.module, c"llvm.coro.resume", &mut [], &mut [frame.as_value_ref()])?;
        self.kept.truncate(mark);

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
        self.release(object.into())?;
        self.rethrow(thrown)?;

        Ok(value)
    }
}
