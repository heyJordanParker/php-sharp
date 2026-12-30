//! `parse` of a collection, and `Json.parse` of a type with a plan, which sharp/runtime reads.

use inkwell::AddressSpace;
use inkwell::values::BasicValue;
use inkwell::values::BasicValueEnum;
use inkwell::values::IntValue;
use inkwell::values::PointerValue;
use inkwell::values::StructValue;

use super::Failure;
use super::layouts;
use super::Writer;
use super::borrow::without_site;
use super::trace::private;
use super::value_type;
use crate::mir::CaseValue;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Missing;
use crate::mir::Plan;
use crate::mir::PlannedClass;
use crate::mir::Statement;
use crate::mir::Type;

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// Calls `sharp_parse`, and sets `read` and `problems` to what it wrote, null for what it didn't.
    pub(super) fn parsed(
        &mut self,
        shape: &[u8],
        value: &'body Expression,
        read: Local,
        problems: Local,
    ) -> Result<IntValue<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let integer = self.context.i64_type();
        let value = self.value(value)?;
        let held = self.array(value.get_type(), &[value])?;
        let mixed = value_type(self.context, Type::Mixed);
        let written = self.array(mixed, &[mixed.const_zero()])?;
        let none: BasicValueEnum<'context> = pointer.const_null().into();
        let told = self.array(none.get_type(), &[none])?;
        let [shape, length] = self.text(shape);
        let parameters = [pointer.into(), pointer.into(), integer.into(), pointer.into(), pointer.into()];
        let signature = self.context.bool_type().fn_type(&parameters, false);
        let parses = self
            .module
            .get_function("sharp_parse")
            .unwrap_or_else(|| self.module.add_function("sharp_parse", signature, None));
        let arguments = [held.into(), shape, length, told.into(), written.into()];
        let fits = self.builder.build_call(parses, &arguments, "")?;
        let fits = fits.try_as_basic_value().basic().ok_or(Failure::new("`sharp_parse` gives a value"))?;
        self.release(value)?;
        for (local, out) in [(read, written), (problems, told)] {
            let local = self.locals[local.0];
            let old = self.builder.build_load(pointer, local, "")?;
            let new = self.builder.build_load(pointer, out, "")?;
            self.builder.build_store(local, new)?;
            self.release(old)?;
        }

        Ok(fits.into_int_value())
    }

    /// Calls `sharp_json_typed`, which sets `read` to what the plan builds from the text where it builds one. It gives
    /// false in place of a call where an object of the plan takes more than its constructor's plain writes to build.
    pub(super) fn typed_json(
        &mut self,
        text: &'body Expression,
        plan: &Plan,
        read: Local,
    ) -> Result<IntValue<'context>, Failure> {
        let Some(plan) = self.typed_plan(plan)? else {
            return Ok(self.context.bool_type().const_zero());
        };
        let pointer = self.context.ptr_type(AddressSpace::default());
        let (text, lent) = self.lend_beside(text, &[], false)?;
        let slot = self.array(pointer.into(), &[pointer.const_null().into()])?;
        let signature = self.context.bool_type().fn_type(&[pointer.into(), pointer.into(), pointer.into()], false);
        let reads = self
            .module
            .get_function("sharp_json_typed")
            .unwrap_or_else(|| self.module.add_function("sharp_json_typed", signature, None));
        let fits = self.called(reads, &[text.into(), plan.into(), slot.into()])?.into_int_value();
        self.let_go(text, lent)?;
        let held = self.builder.build_load(pointer, slot, "")?;
        self.store(self.locals[read.0], held)?;

        Ok(fits)
    }

    /// The plan as sharp/runtime reads it, or none for one with an object it can't build.
    fn typed_plan(&self, plan: &Plan) -> Result<Option<PointerValue<'context>>, Failure> {
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let mut classes = Vec::with_capacity(plan.classes.len());
        for planned in &plan.classes {
            let Some(class) = self.typed_class(planned)? else {
                return Ok(None);
            };
            classes.push(class);
        }
        let mut enums = Vec::with_capacity(plan.enums.len());
        for (class, cases) in &plan.enums {
            // A case takes its number once code reads it.
            if self.declared[class.0].numbered {
                return Ok(None);
            }
            let cases: Vec<StructValue<'context>> = cases
                .iter()
                .map(|(value, case)| {
                    let object = self.classes[class.0].cases[*case];
                    let (text, int) = match value {
                        CaseValue::Text(text) => (self.typed_words(text), 0),
                        CaseValue::Int(int) => ([pointer.const_null().into(), integer.const_zero().into()], *int),
                    };
                    let int = integer.const_int(int.cast_unsigned(), true);

                    self.context.const_struct(&[text[0], text[1], int.into(), object.into()], false)
                })
                .collect();
            let count = integer.const_int(cases.len() as u64, false);
            enums.push(self.context.const_struct(&[count.into(), self.typed_list(&cases).into()], false));
        }
        let [shape, length] = self.typed_words(&plan.shape);
        let plan = [shape, length, self.typed_list(&classes).into(), self.typed_list(&enums).into()];
        let plan = self.context.const_struct(&plan, false);

        Ok(Some(private(self.module, plan.get_type().into(), &plan).as_pointer_value()))
    }

    /// The class of a plan: an object as its constructor leaves it, and what the text gives of it.
    fn typed_class(&self, planned: &PlannedClass) -> Result<Option<StructValue<'context>>, Failure> {
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let (class, layout) = (&self.declared[planned.class.0], &self.classes[planned.class.0]);
        if class.numbered || class.destructs || class.exception.is_some() || !class.late.is_empty() {
            return Ok(None);
        }
        // What the constructor writes to each slot.
        let mut writes: Vec<Option<&Expression>> = vec![None; class.fields.len()];
        for statement in &self.program[planned.constructor.0].body {
            let write = match statement {
                Statement::Line(_) | Statement::Return(None) => continue,
                Statement::Evaluate(write) => without_site(write),
                _ => return Ok(None),
            };
            match write {
                Expression::SetField(object, written, slot, value)
                    if *written == planned.class && *without_site(object) == Expression::Local(Local(0)) =>
                {
                    writes[*slot] = Some(without_site(value));
                }
                _ => return Ok(None),
            }
        }

        let mut image = Vec::with_capacity(class.fields.len());
        for (write, kind) in writes.iter().zip(&class.fields) {
            image.push(match write {
                None => Some(value_type(self.context, *kind).const_zero()),
                Some(value) => self.typed_constant(value, *kind),
            });
        }
        let mut given = Vec::with_capacity(planned.arguments.len() + planned.fields.len());
        for (place, field) in planned.arguments.iter().enumerate() {
            let taken = Expression::Local(Local(place + 1));
            let mut slots = writes.iter().enumerate().filter(|(_, write)| **write == Some(&taken));
            let (Some((slot, _)), None) = (slots.next(), slots.next()) else {
                return Ok(None);
            };
            given.push((slot, field));
        }
        given.extend(planned.fields.iter().map(|(slot, field)| (*slot, field)));

        let mut fields = Vec::with_capacity(given.len());
        for (slot, field) in &given {
            let kind = class.fields[*slot];
            let (held, optional) = match &field.missing {
                Missing::Refused => (None, false),
                Missing::Kept => (image[*slot], image[*slot].is_some()),
                Missing::Value(value) => {
                    let held = self.typed_constant(value, kind);

                    (held, held.is_some())
                }
            };
            image[*slot] = Some(held.unwrap_or_else(|| value_type(self.context, kind).const_zero()));
            let index = u32::try_from(*slot).map_err(|_| Failure::new("a class has too many fields"))? + layout.header;
            let indices = [integer.const_zero(), self.context.i32_type().const_int(u64::from(index), false)];
            // SAFETY: the address is of a slot the object has, counted from no object, so it is the slot's offset.
            let offset = unsafe { pointer.const_null().const_gep(layout.object, &indices) }.const_to_int(integer);
            let ([key, key_length], [shape, shape_length]) =
                (self.typed_words(&field.key), self.typed_words(&field.shape));
            let optional = integer.const_int(u64::from(optional), false);
            let parts = [key, key_length, shape, shape_length, offset.into(), optional.into()];
            fields.push(self.context.const_struct(&parts, false));
        }
        // A slot whose first value is no constant is one the text has to give.
        let Some(image) = image.into_iter().collect::<Option<Vec<_>>>() else {
            return Ok(None);
        };
        let header = layouts::constant_start(self.context, 1, layout.table);
        let image: Vec<BasicValueEnum<'context>> = header.into_iter().chain(image).collect();
        let image = self.context.const_struct(&image, false);
        let image = private(self.module, image.get_type().into(), &image);
        layouts::place_later(self.context, self.module, image, layout.table);
        let image = image.as_pointer_value();
        let size = layout.object.size_of().ok_or(Failure::new("a class has no size"))?;
        let count = integer.const_int(fields.len() as u64, false);

        Ok(Some(
            self.context
                .const_struct(&[image.into(), size.into(), count.into(), self.typed_list(&fields).into()], false),
        ))
    }

    /// The value as a constant, or none for one that code works out.
    fn typed_constant(&self, value: &Expression, kind: Type) -> Option<BasicValueEnum<'context>> {
        let integer = self.context.i64_type();
        Some(match value {
            Expression::At(_, value) => self.typed_constant(value, kind)?,
            Expression::Null(_) => value_type(self.context, kind).const_zero(),
            Expression::Int(value) if kind == Type::Int => integer.const_int(value.cast_unsigned(), true).into(),
            Expression::Float(value) if kind == Type::Float => self.context.f64_type().const_float(*value).into(),
            Expression::Bool(value) if kind == Type::Bool => {
                self.context.bool_type().const_int(u64::from(*value), false).into()
            }
            Expression::Text(text) if kind == Type::Text => self.literal(text).into(),
            Expression::Case(class, case) if !self.declared[class.0].numbered => {
                self.classes[class.0].cases[*case].into()
            }
            Expression::Some(value) => {
                let held = match kind {
                    Type::MaybeInt => Type::Int,
                    Type::MaybeFloat => Type::Float,
                    Type::MaybeBool => Type::Bool,
                    _ => return self.typed_constant(value, kind),
                };
                let there = self.context.bool_type().const_int(1, false).into();

                self.context.const_struct(&[self.typed_constant(value, held)?, there], false).into()
            }
            _ => return None,
        })
    }

    /// The bytes and their number, as constants.
    fn typed_words(&self, bytes: &[u8]) -> [BasicValueEnum<'context>; 2] {
        let held = self.context.const_string(bytes, false);
        let global = private(self.module, held.get_type().into(), &held).as_pointer_value();

        [global.into(), self.context.i64_type().const_int(bytes.len() as u64, false).into()]
    }

    /// Where a constant list of the values starts.
    fn typed_list(&self, values: &[StructValue<'context>]) -> PointerValue<'context> {
        let Some(first) = values.first() else {
            return self.context.ptr_type(AddressSpace::default()).const_null();
        };
        let list = first.get_type().const_array(values);

        private(self.module, list.get_type().into(), &list as &dyn BasicValue<'context>).as_pointer_value()
    }
}
