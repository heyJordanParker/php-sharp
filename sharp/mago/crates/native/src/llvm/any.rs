//! Reading a value of any type: the tests of what it is, and the value as that type.

use inkwell::AddressSpace;
use inkwell::IntPredicate;
use inkwell::context::Context;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::types::BasicTypeEnum;
use inkwell::values::BasicValueEnum;
use inkwell::values::FunctionValue;
use inkwell::values::IntValue;
use inkwell::values::PointerValue;

use super::COUNTED_TAG;
use super::Counting;
use super::Failure;
use super::Layout;
use super::Writer;
use super::value_type;
use crate::mir;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Type;

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// The collection of the shape as a value of any type, which holds a copy of it and releases it.
    pub(super) fn collected(
        &mut self,
        shape: &[u8],
        value: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let integer = self.context.i64_type();
        let value = self.value(value)?;
        let read = self.array(value.get_type(), &[value])?;
        let mixed = value_type(self.context, Type::Mixed);
        let written = self.array(mixed, &[mixed.const_zero()])?;
        let [shape, length] = self.text(shape);
        let signature =
            self.context.void_type().fn_type(&[pointer.into(), pointer.into(), integer.into(), pointer.into()], false);
        let boxes = self
            .module
            .get_function("sharp_box")
            .unwrap_or_else(|| self.module.add_function("sharp_box", signature, None));
        self.builder.build_call(boxes, &[read.into(), shape, length, written.into()], "")?;
        self.release(value)?;

        Ok(self.builder.build_load(mixed, written, "")?)
    }

    /// Whether the value of any type is of the type, which releases the value.
    pub(super) fn is_kind(&mut self, kind: Type, value: &'body Expression) -> Result<IntValue<'context>, Failure> {
        let tag = match kind {
            Type::Bool => 1,
            Type::Int => 2,
            Type::Float => 3,
            Type::Text => COUNTED_TAG,
            _ => return Err(Failure::new("a value of any type has no test for this type")),
        };
        let value = self.value(value)?;
        let [_, found] = self.words(value)?;
        let tag = found.get_type().const_int(tag, false);
        let same = self.builder.build_int_compare(IntPredicate::EQ, found, tag, "")?;
        self.release(value)?;

        Ok(same)
    }

    /// Whether the value of any type is an object whose table is one of the classes', which releases the value.
    pub(super) fn is_of(
        &mut self,
        classes: &[ClassId],
        value: &'body Expression,
    ) -> Result<IntValue<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let value = self.value(value)?;
        let [word, found] = self.words(value)?;
        let tag = found.get_type().const_int(COUNTED_TAG + 2, false);
        let object = self.builder.build_int_compare(IntPredicate::EQ, found, tag, "")?;
        let before = self.builder.get_insert_block().ok_or(Failure::new("no block to write"))?;
        let (reads, done) = (self.block("reads"), self.block("tested"));
        self.builder.build_conditional_branch(object, reads, done)?;

        self.builder.position_at_end(reads);
        let object = self.builder.build_int_to_ptr(word, pointer, "")?;
        let mut one = self.context.bool_type().const_zero();
        for class in classes {
            let layout = &self.classes[class.0];
            let (header, table) = (layout.object, layout.table);
            let slot = self.builder.build_struct_gep(header, object, 1, "")?;
            let held = self.builder.build_load(pointer, slot, "")?.into_pointer_value();
            let held = self.builder.build_ptr_to_int(held, self.context.i64_type(), "")?;
            let table = self.builder.build_ptr_to_int(table, self.context.i64_type(), "")?;
            let same = self.builder.build_int_compare(IntPredicate::EQ, held, table, "")?;
            one = self.builder.build_or(one, same, "")?;
        }
        self.builder.build_unconditional_branch(done)?;

        self.builder.position_at_end(done);
        let result = self.builder.build_phi(self.context.bool_type(), "")?;
        result.add_incoming(&[(&self.context.bool_type().const_zero(), before), (&one, reads)]);
        self.release(value)?;

        Ok(result.as_basic_value().into_int_value())
    }

    /// The value of any type as the type it is, which takes its holder.
    pub(super) fn unboxed(
        &mut self,
        kind: Type,
        value: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let value = self.value(value)?;
        let [word, _] = self.words(value)?;
        let pointer = self.context.ptr_type(AddressSpace::default());

        Ok(match kind {
            Type::Bool => self.builder.build_int_truncate(word, self.context.bool_type(), "")?.into(),
            Type::Int => word.into(),
            Type::Float => self.builder.build_bit_cast(word, self.context.f64_type(), "")?,
            Type::Text | Type::Object => self.builder.build_int_to_ptr(word, pointer, "")?.into(),
            _ => return Err(Failure::new("a value of any type is not read as this type")),
        })
    }
}

/// The constant sharp/runtime's `Json.encode` reads an object of the class by, as `json::Described` lays it out.
pub(super) fn described<'context>(
    context: &'context Context,
    module: &Module<'context>,
    layout: &Layout<'context>,
    json: &mir::Json<(usize, Vec<u8>)>,
    counting: &Counting<'context, '_>,
    functions: &[FunctionValue<'context>],
) -> Result<PointerValue<'context>, Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let integer = context.i64_type();
    let field = |key: &[u8], (slot, shape): &(usize, Vec<u8>), omits_null: bool| -> Result<_, Failure> {
        let index = u32::try_from(*slot).map_err(|_| Failure::new("a class has too many fields"))? + layout.header;
        let indices = [integer.const_zero(), context.i32_type().const_int(u64::from(index), false)];
        // SAFETY: the address is of a slot the object has, counted from no object, so it is the slot's offset.
        let offset = unsafe { pointer.const_null().const_gep(layout.object, &indices) }.const_to_int(integer);
        let [key, key_length]: [BasicValueEnum<'context>; 2] = words(context, module, key);
        let [shape, shape_length]: [BasicValueEnum<'context>; 2] = words(context, module, shape);
        let omits_null = integer.const_int(u64::from(omits_null), false);

        Ok(context.const_struct(&[key, key_length, shape, shape_length, offset.into(), omits_null.into()], false))
    };
    let (value, tag, fields) = match json {
        mir::Json::Computed(method, gives) => {
            let method = functions.get(method.0).copied().ok_or(Failure::new("a method is missing"))?;
            let writer = computed(context, module, counting, method, *gives)?;

            return Ok(global(context, module, 2, [b"", b""], 0, writer));
        }
        mir::Json::Value(held) => (1, None, vec![field(b"", held, false)?]),
        mir::Json::Object { tag, fields } => (
            0,
            tag.as_ref(),
            fields
                .iter()
                .map(|(key, held, omits_null)| field(key, held, *omits_null))
                .collect::<Result<Vec<_>, _>>()?,
        ),
    };
    let empty: (&[u8], &[u8]) = (b"", b"");
    let (tag_key, tag) = tag.map_or(empty, |(key, name)| (key.as_slice(), name.as_slice()));
    let kinds: [BasicTypeEnum<'context>; 6] =
        [pointer.into(), integer.into(), pointer.into(), integer.into(), integer.into(), integer.into()];
    let each = context.struct_type(&kinds, false);
    let held = each.const_array(&fields);
    let list = module.add_global(held.get_type(), None, "json");
    list.set_initializer(&held);
    list.set_constant(true);
    list.set_linkage(Linkage::Private);
    let count = fields.len();

    Ok(global(context, module, value, [tag_key, tag], count, list.as_pointer_value()))
}

/// The constant of `json::Described`, whose `fields` is the list of them, or the function that writes a computed value.
fn global<'context>(
    context: &'context Context,
    module: &Module<'context>,
    value: u64,
    tags: [&[u8]; 2],
    count: usize,
    fields: PointerValue<'context>,
) -> PointerValue<'context> {
    let integer = context.i64_type();
    let [tag_key, tag_key_length] = words(context, module, tags[0]);
    let [tag, tag_length] = words(context, module, tags[1]);
    let value = integer.const_int(value, false);
    let count = integer.const_int(count as u64, false);
    let described = context
        .const_struct(&[value.into(), tag_key, tag_key_length, tag, tag_length, count.into(), fields.into()], false);
    let global = module.add_global(described.get_type(), None, "json");
    global.set_initializer(&described);
    global.set_constant(true);
    global.set_linkage(Linkage::Private);

    global.as_pointer_value()
}

/// The bytes as a constant of the program: where they are, and how many.
fn words<'context>(
    context: &'context Context,
    module: &Module<'context>,
    bytes: &[u8],
) -> [BasicValueEnum<'context>; 2] {
    let held = context.const_string(bytes, false);
    let global = module.add_global(held.get_type(), None, "json");
    global.set_initializer(&held);
    global.set_constant(true);
    global.set_linkage(Linkage::Private);

    [global.as_pointer_value().into(), context.i64_type().const_int(bytes.len() as u64, false).into()]
}

/// The function `Json.encode` calls for a computed value: it writes what `method` gives of the object into the slot of
/// an `Any`, or gives what the method threw.
fn computed<'context>(
    context: &'context Context,
    module: &Module<'context>,
    counting: &Counting<'context, '_>,
    method: FunctionValue<'context>,
    gives: Type,
) -> Result<PointerValue<'context>, Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let integer = context.i64_type();
    let signature = pointer.fn_type(&[pointer.into(), pointer.into()], false);
    let writer = module.add_function("json.value", signature, Some(Linkage::Internal));
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(writer, "entry"));
    let taken = |index| writer.get_nth_param(index).ok_or(Failure::new("a writer takes an object and a slot"));
    let (object, slot) = (taken(0)?.into_pointer_value(), taken(1)?.into_pointer_value());
    // The method releases the object it takes, which the encoder keeps.
    builder.build_call(counting.retain, &[object.into()], "")?;
    let gave = builder.build_call(method, &[object.into()], "")?.try_as_basic_value().basic();
    let pair = gave.ok_or(Failure::new("a method gives no result"))?.into_struct_value();
    let value = builder.build_extract_value(pair, 0, "")?;
    let thrown = builder.build_extract_value(pair, 1, "")?.into_pointer_value();
    let (throws, gives_value) =
        (context.append_basic_block(writer, "throws"), context.append_basic_block(writer, "gives"));
    let fine = builder.build_is_null(thrown, "")?;
    builder.build_conditional_branch(fine, gives_value, throws)?;
    builder.position_at_end(throws);
    builder.build_return(Some(&thrown))?;
    builder.position_at_end(gives_value);
    let (word, tag) = match gives {
        Type::Int => (value.into_int_value(), 2),
        Type::Float => (builder.build_bit_cast(value, integer, "")?.into_int_value(), 3),
        Type::Text => (builder.build_ptr_to_int(value.into_pointer_value(), integer, "")?, COUNTED_TAG),
        _ => return Err(Failure::new("a struct is backed by a value of this type")),
    };
    builder.build_store(slot, word)?;
    // SAFETY: a slot of an `Any` is two words, and this is its second.
    let second = unsafe { builder.build_gep(integer, slot, &[integer.const_int(1, false)], "")? };
    builder.build_store(second, integer.const_int(tag, false))?;
    builder.build_return(Some(&pointer.const_null()))?;

    Ok(writer.as_global_value().as_pointer_value())
}
