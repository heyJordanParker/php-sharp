//! Works out in place what a function of one or two numbers gives, as a call takes longer than the few steps.

use inkwell::FloatPredicate;
use inkwell::IntPredicate;
use inkwell::intrinsics::Intrinsic;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValueEnum;

use super::Failure;
use super::Writer;
use crate::mir::Expression;

pub(super) const ABSOLUTE: &str = "sharp_abs_int";
pub(super) const GREATER: &str = "sharp_greater_int";
pub(super) const LESSER: &str = "sharp_lesser_int";

/// Whether the function is one of those that are worked out in place.
pub(super) fn is_in_place(symbol: &str) -> bool {
    let floats = ["sharp_sqrt", "sharp_abs_float", "sharp_greater_float", "sharp_lesser_float"];

    floats.contains(&symbol) || [ABSOLUTE, GREATER, LESSER].contains(&symbol)
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// The result of the function that [`is_in_place`].
    pub(super) fn in_place(
        &mut self,
        symbol: &str,
        arguments: &'body [Expression],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let values = arguments.iter().map(|value| self.value(value)).collect::<Result<Vec<_>, _>>()?;
        let no_wrap = self.context.bool_type().const_zero().into();

        Ok(match (symbol, values.as_slice()) {
            ("sharp_sqrt", [value]) => self.intrinsic("llvm.sqrt", &[(*value).into()])?,
            ("sharp_abs_float", [value]) => self.intrinsic("llvm.fabs", &[(*value).into()])?,
            (ABSOLUTE, [value]) => self.intrinsic("llvm.abs", &[(*value).into(), no_wrap])?,
            (GREATER | LESSER, [first, second]) => {
                let is = if symbol == GREATER { IntPredicate::SGT } else { IntPredicate::SLT };
                let takes = self.builder.build_int_compare(is, second.into_int_value(), first.into_int_value(), "")?;

                self.builder.build_select(takes, *second, *first, "")?
            }
            // The first stays where neither is greater or less, as with a NaN.
            ("sharp_greater_float" | "sharp_lesser_float", [first, second]) => {
                let is = if symbol == "sharp_greater_float" { FloatPredicate::OGT } else { FloatPredicate::OLT };
                let (one, two) = (first.into_float_value(), second.into_float_value());
                let takes = self.builder.build_float_compare(is, two, one, "")?;

                self.builder.build_select(takes, *second, *first, "")?
            }
            _ => return Err(Failure::new("a function of numbers takes one or two")),
        })
    }

    /// The result of LLVM's function of the name for the type of the first argument.
    pub(super) fn intrinsic(
        &self,
        name: &str,
        arguments: &[BasicMetadataValueEnum<'context>],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let kind = match arguments.first() {
            Some(BasicMetadataValueEnum::IntValue(value)) => value.get_type().into(),
            Some(BasicMetadataValueEnum::FloatValue(value)) => value.get_type().into(),
            _ => return Err(Failure::new("a function of numbers takes one or two")),
        };
        let declared = Intrinsic::find(name)
            .and_then(|found| found.get_declaration(self.module, &[kind]))
            .ok_or(Failure::new("LLVM lacks a function of numbers"))?;
        let call = self.builder.build_call(declared, arguments, "")?;

        call.try_as_basic_value().basic().ok_or(Failure::new("a function of numbers gives none"))
    }
}
