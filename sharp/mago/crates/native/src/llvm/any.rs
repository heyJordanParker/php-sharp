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
use super::ExceptionLayout;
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

    /// The collection of the shape as JSON, or null where it has none, as the runtime writes it with `how`.
    pub(super) fn encoded(
        &mut self,
        shape: &[u8],
        held: &'body Expression,
        how: [&'body Expression; 2],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let integer = self.context.i64_type();
        let (held, lent) = self.lend(held)?;
        let read = self.array(held.get_type(), &[held])?;
        let [flags, indent] = [self.value(how[0])?, self.value(how[1])?];
        let [shape, length] = self.text(shape);
        let signature =
            pointer.fn_type(&[pointer.into(), pointer.into(), integer.into(), integer.into(), integer.into()], false);
        let encode = self.runtime_function("sharp_json_encode_held", signature);
        let given = [read.into(), shape, length, flags.into(), indent.into()];
        let written = self.called(encode, &given)?;
        self.let_go(held, lent)?;

        Ok(written)
    }

    /// Whether the value of any type is of the type, which releases the value.
    pub(super) fn is_kind(&mut self, kind: Type, value: &'body Expression) -> Result<IntValue<'context>, Failure> {
        let tag = match kind {
            Type::Bool => 1,
            Type::Int => 2,
            Type::Float => 3,
            Type::Text => COUNTED_TAG,
            Type::Object => COUNTED_TAG + 2,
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

    /// Whether the exception is not null and holds one of `tags`.
    pub(super) fn thrown_is(&mut self, tags: &[u64], value: &'body Expression) -> Result<IntValue<'context>, Failure> {
        let value = self.value(value)?;
        let exception = value.into_pointer_value();
        let none = self.builder.build_is_null(exception, "")?;
        let before = self.builder.get_insert_block().ok_or(Failure::new("no block to write"))?;
        let (reads, done) = (self.block("reads"), self.block("tested"));
        self.builder.build_conditional_branch(none, done, reads)?;

        self.builder.position_at_end(reads);
        let integer = self.context.i64_type();
        let slot = self.builder.build_struct_gep(self.exception.object, exception, ExceptionLayout::KIND, "")?;
        let kind = self.builder.build_load(integer, slot, "")?.into_int_value();
        let mut one = self.context.bool_type().const_zero();
        for tag in tags {
            let same = self.builder.build_int_compare(IntPredicate::EQ, kind, integer.const_int(*tag, false), "")?;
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

        self.unboxed_value(kind, value)
    }

    pub(super) fn unboxed_value(
        &self,
        kind: Type,
        value: BasicValueEnum<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let [word, tag] = self.words(value)?;
        let pointer = self.context.ptr_type(AddressSpace::default());

        let held = match kind {
            Type::MaybeInt => Some(Type::Int),
            Type::MaybeFloat => Some(Type::Float),
            Type::MaybeBool => Some(Type::Bool),
            _ => None,
        };
        let there = match held {
            Some(_) => Some(self.builder.build_int_compare(IntPredicate::NE, tag, tag.get_type().const_zero(), "")?),
            None => None,
        };
        let read: BasicValueEnum<'context> = match held.unwrap_or(kind) {
            Type::Bool => self.builder.build_int_truncate(word, self.context.bool_type(), "")?.into(),
            Type::Int => word.into(),
            Type::Float => self.builder.build_bit_cast(word, self.context.f64_type(), "")?,
            Type::Text | Type::Object => self.builder.build_int_to_ptr(word, pointer, "")?.into(),
            _ => return Err(Failure::new("a value of any type is not read as this type")),
        };
        let Some(there) = there else {
            return Ok(read);
        };
        let kind = self.context.struct_type(&[read.get_type(), self.context.bool_type().into()], false);
        let held = self.builder.build_insert_value(kind.get_undef(), read, 0, "")?.into_struct_value();
        let held = self.builder.build_insert_value(held, there, 1, "")?.into_struct_value();

        Ok(held.into())
    }
}

/// The constant sharp/runtime's `Json.encode` reads an object of the class by, as `json::Described` lays it out.
pub(super) fn described<'context>(
    context: &'context Context,
    module: &Module<'context>,
    layout: &Layout<'context>,
    json: Option<&mir::Json<mir::JsonRead>>,
    writes: Option<mir::FunctionId>,
    functions: &dyn Fn(mir::FunctionId) -> FunctionValue<'context>,
    releases: FunctionValue<'context>,
    copy: PointerValue<'context>,
) -> Result<PointerValue<'context>, Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let integer = context.i64_type();
    let words = |bytes: &[u8]| {
        let held = context.const_string(bytes, false);
        let global = module.add_global(held.get_type(), None, "json");
        global.set_initializer(&held);
        global.set_constant(true);
        global.set_linkage(Linkage::Private);

        [global.as_pointer_value().into(), integer.const_int(bytes.len() as u64, false).into()]
    };
    let call = |function: mir::FunctionId| read_into(context, module, functions(function), releases);
    let field = |key: &[u8], held: &mir::JsonRead, omits_null: bool, sealed: &[u8]| -> Result<_, Failure> {
        let (offset, shape, read) = match held {
            mir::JsonRead::Slot(slot, shape) => {
                let index =
                    u32::try_from(*slot).map_err(|_| Failure::new("a class has too many fields"))? + layout.header;
                let indices = [integer.const_zero(), context.i32_type().const_int(u64::from(index), false)];
                // SAFETY: the address is of a slot the object has, counted from no object, so it is the slot's offset.
                let offset = unsafe { pointer.const_null().const_gep(layout.object, &indices) }.const_to_int(integer);

                (offset, shape.as_slice(), pointer.const_null())
            }
            mir::JsonRead::Call(function) => (integer.const_zero(), b"a".as_slice(), call(*function)?),
        };
        let [key, key_length]: [BasicValueEnum<'context>; 2] = words(key);
        let [shape, shape_length]: [BasicValueEnum<'context>; 2] = words(shape);
        let omits_null = integer.const_int(u64::from(omits_null), false);

        let [sealed, sealed_length]: [BasicValueEnum<'context>; 2] = words(sealed);
        let parts = [
            key,
            key_length,
            shape,
            shape_length,
            offset.into(),
            omits_null.into(),
            read.into(),
            sealed,
            sealed_length,
        ];

        Ok(context.const_struct(&parts, false))
    };
    let (value, tag, fields) = match json {
        // A class that only writes itself has no field to fall back on.
        None => (1, None, Vec::new()),
        Some(mir::Json::Value(held)) => (1, None, vec![field(b"", held, false, b"")?]),
        Some(mir::Json::Secret(held)) => (2, None, vec![field(b"", held, false, b"")?]),
        Some(mir::Json::Object { tag, fields }) => (
            0,
            tag.as_ref(),
            fields
                .iter()
                .map(|member| field(&member.key, &member.held, member.omits_null, &member.sealed))
                .collect::<Result<Vec<_>, _>>()?,
        ),
    };
    let empty: (&[u8], &[u8]) = (b"", b"");
    let (tag_key, tag) = tag.map_or(empty, |(key, name)| (key.as_slice(), name.as_slice()));
    let kinds: [BasicTypeEnum<'context>; 9] = [
        pointer.into(),
        integer.into(),
        pointer.into(),
        integer.into(),
        integer.into(),
        integer.into(),
        pointer.into(),
        pointer.into(),
        integer.into(),
    ];
    let each = context.struct_type(&kinds, false);
    let held = each.const_array(&fields);
    let list = module.add_global(held.get_type(), None, "json");
    list.set_initializer(&held);
    list.set_constant(true);
    list.set_linkage(Linkage::Private);
    let [tag_key, tag_key_length] = words(tag_key);
    let [tag, tag_length] = words(tag);
    let value = integer.const_int(value, false);
    let count = integer.const_int(fields.len() as u64, false);
    let writes = writes.map(call).transpose()?.unwrap_or_else(|| pointer.const_null());
    let described = context.const_struct(
        &[
            value.into(),
            tag_key,
            tag_key_length,
            tag,
            tag_length,
            count.into(),
            list.as_pointer_value().into(),
            writes.into(),
            copy.into(),
        ],
        false,
    );
    let global = module.add_global(described.get_type(), None, "json");
    global.set_initializer(&described);
    global.set_constant(true);
    global.set_linkage(Linkage::Private);

    Ok(global.as_pointer_value())
}

/// The function the runtime calls for `function`, which takes an object and gives a value of any type: it takes a holder
/// of the object and where to write the value, and gives what `function` threw, or null.
fn read_into<'context>(
    context: &'context Context,
    module: &Module<'context>,
    function: FunctionValue<'context>,
    releases: FunctionValue<'context>,
) -> Result<PointerValue<'context>, Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let signature = pointer.fn_type(&[pointer.into(), pointer.into()], false);
    let written = module.add_function("json_read", signature, Some(Linkage::Private));
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(written, "entry"));
    let missing = || Failure::new("a function `Json.encode` calls takes no object");
    let object = written.get_nth_param(0).ok_or_else(missing)?;
    let out = written.get_nth_param(1).ok_or_else(missing)?.into_pointer_value();
    let given = builder.build_call(function, &[object.into()], "")?.try_as_basic_value().basic();
    let given = given.ok_or_else(missing)?.into_struct_value();
    // The runtime gives the object a holder, which the function only borrows.
    builder.build_call(releases, &[object.into()], "")?;
    let value = builder.build_extract_value(given, 0, "")?;
    builder.build_store(out, value)?;
    let thrown = builder.build_extract_value(given, 1, "")?;
    builder.build_return(Some(&thrown))?;

    Ok(written.as_global_value().as_pointer_value())
}
