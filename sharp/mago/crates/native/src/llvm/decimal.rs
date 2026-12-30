//! The arithmetic of two numbers whose digits lie in a word each, as sharp/runtime's `decimal` lays them out. Compiled
//! code multiplies two itself, and adds and compares two of one scale. It calls the runtime for any other.

use inkwell::IntPredicate;
use inkwell::attributes::Attribute;
use inkwell::attributes::AttributeLoc;
use inkwell::values::BasicValueEnum;
use inkwell::values::FunctionValue;
use inkwell::values::IntValue;

use super::Failure;
use super::Writer;
use super::value_type;
use crate::mir::Type;

/// The tag of a number whose digits lie in its word, as sharp/runtime's `decimal` writes it.
const FEW: u64 = 2;

/// The bits of the word that say how many digits stand after the point.
const SCALE: u64 = (1 << 6) - 1;

/// What compiled code works out itself.
#[derive(Clone, Copy, PartialEq)]
enum Work {
    Add,
    Subtract,
    Multiply,
    Compare,
}

impl Work {
    fn of(symbol: &str) -> Option<Self> {
        match symbol {
            "sharp_decimal_add" => Some(Self::Add),
            "sharp_decimal_sub" => Some(Self::Subtract),
            "sharp_decimal_mul" => Some(Self::Multiply),
            "sharp_decimal_compare" => Some(Self::Compare),
            _ => None,
        }
    }
}

impl<'context> Writer<'context, '_, '_> {
    /// What the function of the runtime gives for the numbers, which `call` writes the call of. It is called where
    /// a number's digits don't lie in a word, or the answer's.
    pub(super) fn of_numbers(
        &self,
        symbol: &str,
        numbers: &[BasicValueEnum<'context>],
        call: impl FnOnce(&Self) -> Result<BasicValueEnum<'context>, Failure>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (Some(work), [first, second]) = (Work::of(symbol), numbers) else {
            return call(self);
        };
        let integer = self.context.i64_type();
        let ([first, first_tag], [second, second_tag]) = (self.words(*first)?, self.words(*second)?);
        let few = integer.const_int(FEW, false);
        let is_few = |tag| self.builder.build_int_compare(IntPredicate::EQ, tag, few, "");
        let mut both = self.builder.build_and(is_few(first_tag)?, is_few(second_tag)?, "")?;
        if work != Work::Multiply {
            let differ = self.builder.build_xor(first, second, "")?;
            let differ = self.builder.build_and(differ, integer.const_int(SCALE, false), "")?;
            let alike = self.builder.build_int_compare(IntPredicate::EQ, differ, integer.const_zero(), "")?;
            both = self.builder.build_and(both, alike, "")?;
        }
        let (words, calls, after) = (self.block("words"), self.block("calls"), self.block("after"));
        self.expect(both, words, calls)?;
        self.builder.position_at_end(words);
        let (answer, fits) = self.of_words(work, first, second)?;
        let words = self.current()?;
        match fits {
            Some(fits) => self.expect(fits, after, calls)?,
            None => {
                self.builder.build_unconditional_branch(after)?;
            }
        }
        self.builder.position_at_end(calls);
        let called = call(self)?;
        let calls = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let phi = self.builder.build_phi(called.get_type(), "")?;
        phi.add_incoming(&[(&answer, words), (&called, calls)]);

        Ok(phi.as_basic_value())
    }

    /// The answer for two words of one scale, and whether it fits a word, where it may not.
    fn of_words(
        &self,
        work: Work,
        first: IntValue<'context>,
        second: IntValue<'context>,
    ) -> Result<(BasicValueEnum<'context>, Option<IntValue<'context>>), Failure> {
        let integer = self.context.i64_type();
        if work == Work::Compare {
            let order = |predicate| -> Result<IntValue<'context>, Failure> {
                let holds = self.builder.build_int_compare(predicate, first, second, "")?;

                Ok(self.builder.build_int_z_extend(holds, integer, "")?)
            };
            let order = self.builder.build_int_sub(order(IntPredicate::SGT)?, order(IntPredicate::SLT)?, "")?;

            return Ok((order.into(), None));
        }
        let scale = integer.const_int(SCALE, false);
        let digits = integer.const_int(!SCALE, false);
        let (answer, fits) = if work == Work::Multiply {
            // The digits of the first one stay where the word has them.
            let (first_digits, first_scale) =
                (self.builder.build_and(first, digits, "")?, self.builder.build_and(first, scale, "")?);
            let bits = integer.const_int(u64::from(SCALE.count_ones()), false);
            let second_digits = self.builder.build_right_shift(second, bits, true, "")?;
            let (product, overflows) = self.overflowing("llvm.smul.with.overflow", first_digits, second_digits)?;
            let scales = self.builder.build_int_add(first_scale, self.builder.build_and(second, scale, "")?, "")?;
            let short = self.builder.build_int_compare(IntPredicate::ULE, scales, scale, "")?;
            let fits = self.builder.build_and(self.builder.build_not(overflows, "")?, short, "")?;

            (self.builder.build_or(product, scales, "")?, fits)
        } else {
            // The scale stays the first one's, as the second is without its own.
            let digits = self.builder.build_and(second, digits, "")?;
            let intrinsic = if work == Work::Add { "llvm.sadd.with.overflow" } else { "llvm.ssub.with.overflow" };
            let (sum, overflows) = self.overflowing(intrinsic, first, digits)?;

            (sum, self.builder.build_not(overflows, "")?)
        };
        let empty = value_type(self.context, Type::Mixed).into_struct_type().const_zero();
        let held = self.builder.build_insert_value(empty, answer, 0, "")?;
        let held = self.builder.build_insert_value(held, integer.const_int(FEW, false), 1, "")?;

        Ok((held.into_struct_value().into(), Some(fits)))
    }

    /// Tells LLVM that the function only reads what it takes, so what it knows of the program's memory stays so.
    pub(super) fn describe_number(&self, symbol: &str, function: FunctionValue<'context>) {
        if !symbol.starts_with("sharp_decimal_") {
            return;
        }
        // Each of LLVM's kinds of memory has two bits: it reads any, and what it allocates is of the second kind.
        let memory = 0b01_01_01_01_11_01;
        for (name, value) in [("nounwind", 0), ("willreturn", 0), ("memory", memory)] {
            let kind = Attribute::get_named_enum_kind_id(name);
            function.add_attribute(AttributeLoc::Function, self.context.create_enum_attribute(kind, value));
        }
    }
}
