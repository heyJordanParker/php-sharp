//! Reads what a `match` over a few numbers, or over the cases of an enum, gives from a list in the program.
//!
//! `match (day) { Weekday.Monday => "mon", Weekday.Tuesday => "tues", … }` compares the day with one case after the
//! other, and LLVM makes a jump of it that a processor can't tell ahead. Where the source writes each value, the values
//! stand in the program in the order of the cases, and where the case lies says which one it is.

use inkwell::IntPredicate;
use inkwell::module::Linkage;
use inkwell::types::BasicTypeEnum;
use inkwell::values::BasicValueEnum;
use inkwell::values::IntValue;

use super::Failure;
use super::Writer;
use super::borrow::without_site;
use crate::mir::Binary;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Type;

/// The fewest values that are read from a list. A processor picks one of fewer as fast.
const FEWEST: usize = 3;

/// How many numbers the list has a place for that the source doesn't name.
const MOST_GAPS: usize = 3;

/// What a local is asked to be.
#[derive(Clone, Copy, PartialEq)]
enum Asked {
    Number,
    Case(ClassId),
}

/// The local that the condition asks for one number or case, and which.
fn asked(condition: &Expression) -> Option<(Local, Asked, i64)> {
    let Expression::Binary(Binary::Equal, Type::Int | Type::Object, first, second) = without_site(condition) else {
        return None;
    };
    match (without_site(first), without_site(second)) {
        (Expression::Local(local), Expression::Int(number)) => Some((*local, Asked::Number, *number)),
        (Expression::Local(local), Expression::Case(class, index)) => {
            Some((*local, Asked::Case(*class), *index as i64))
        }
        _ => None,
    }
}

/// The type of the value, where the source writes it.
fn kind_of(value: &Expression) -> Option<Type> {
    match without_site(value) {
        Expression::Int(_) => Some(Type::Int),
        Expression::Float(_) => Some(Type::Float),
        Expression::Bool(_) => Some(Type::Bool),
        Expression::Text(_) => Some(Type::Text),
        _ => None,
    }
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// The value of a condition's sides, where it asks a local for one of a few numbers or cases after the other, and
    /// the source writes the value for each.
    pub(super) fn listed(
        &mut self,
        condition: &'body Expression,
        then: &'body Expression,
        otherwise: &'body Expression,
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let (Some((local, asks, first)), Some(kind)) = (asked(condition), kind_of(then)) else {
            return Ok(None);
        };
        let mut values = vec![(first, then)];
        let mut rest = without_site(otherwise);
        while let Expression::Conditional(condition, then, otherwise) = rest
            && let Some((_, _, number)) = asked(condition).filter(|(other, kind, _)| (*other, *kind) == (local, asks))
        {
            if values.iter().all(|(known, _)| *known != number) {
                values.push((number, then));
            }
            rest = without_site(otherwise);
        }
        // The last case is asked for where nothing else is left.
        if let Expression::Then(condition, last) = rest
            && asked(condition).is_some()
        {
            rest = last;
        }
        let alike = values.iter().map(|(_, value)| *value).chain([rest]).all(|value| kind_of(value) == Some(kind));
        let low = values.iter().map(|(number, _)| *number).min().unwrap_or(0);
        let high = values.iter().map(|(number, _)| *number).max().unwrap_or(0);
        let length = high.checked_sub(low).and_then(|length| usize::try_from(length).ok()).unwrap_or(usize::MAX);
        if !alike || values.len() + 1 < FEWEST || length >= values.len() + MOST_GAPS {
            return Ok(None);
        }

        let mut list = Vec::with_capacity(length + 1);
        for number in low..=high {
            let value = values.iter().find(|(known, _)| *known == number).map_or(rest, |(_, value)| *value);
            list.push(self.value(value)?);
        }
        let other = self.value(rest)?;
        let place = self.place_of(local, asks, low)?;

        self.read_listed(&list, other, place).map(Some)
    }

    /// How far the number that the local holds, or that of its case, is past the lowest one. No object but a case of
    /// the class has one that the class has.
    fn place_of(&self, local: Local, asks: Asked, low: i64) -> Result<IntValue<'context>, Failure> {
        let integer = self.context.i64_type();
        let value = self.load(local.0)?;
        let number = match asks {
            Asked::Number => value.into_int_value(),
            Asked::Case(class) => {
                let layout = &self.classes[class.0];
                let size = layout.object.size_of().ok_or(Failure::new("a case has no size"))?;
                let place = self.builder.build_ptr_to_int(value.into_pointer_value(), integer, "")?;
                let start = self.builder.build_ptr_to_int(layout.cases[0], integer, "")?;
                let past = self.builder.build_int_sub(place, start, "")?;

                self.builder.build_int_unsigned_div(past, size, "")?
            }
        };
        let low = integer.const_int(low.cast_unsigned(), true);

        Ok(self.builder.build_int_sub(number, low, "")?)
    }

    /// The value at the place of the list, or `other` where it has none there.
    fn read_listed(
        &self,
        list: &[BasicValueEnum<'context>],
        other: BasicValueEnum<'context>,
        place: IntValue<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let kind = other.get_type();
        let held = match kind {
            BasicTypeEnum::FloatType(kind) => {
                kind.const_array(&list.iter().map(|value| value.into_float_value()).collect::<Vec<_>>())
            }
            BasicTypeEnum::PointerType(kind) => {
                kind.const_array(&list.iter().map(|value| value.into_pointer_value()).collect::<Vec<_>>())
            }
            _ => {
                let numbers: Vec<_> = list.iter().map(|value| value.into_int_value()).collect();

                kind.into_int_type().const_array(&numbers)
            }
        };
        let values = self.module.add_global(held.get_type(), None, "listed");
        values.set_initializer(&held);
        values.set_constant(true);
        values.set_unnamed_addr(true);
        values.set_linkage(Linkage::Private);

        let length = self.context.i64_type().const_int(list.len() as u64, false);
        let has = self.builder.build_int_compare(IntPredicate::ULT, place, length, "")?;
        let (reads, after) = (self.block("reads"), self.block("after"));
        let before = self.current()?;
        self.expect(has, reads, after)?;
        self.builder.position_at_end(reads);
        // SAFETY: the list has a value at the place.
        let slot = unsafe { self.builder.build_in_bounds_gep(kind, values.as_pointer_value(), &[place], "")? };
        let read = self.builder.build_load(kind, slot, "")?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let phi = self.builder.build_phi(kind, "")?;
        phi.add_incoming(&[(&other, before), (&read, reads)]);

        Ok(phi.as_basic_value())
    }
}
