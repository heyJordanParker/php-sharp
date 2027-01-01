//! [`Expression::Sorted`] and [`Expression::Ranked`]: the runtime's sort, asking a function of the program for the order.

use inkwell::AddressSpace;
use inkwell::module::Linkage;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValueEnum;

use super::Failure;
use super::Writer;
use super::value_type;
use crate::mir::Expression;
use crate::mir::FunctionId;
use crate::mir::Type;

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// What the runtime's `sort` gives for the list, by what `order` gives for two values of the type. The runtime takes
    /// that as a function of its own convention, which keeps the first thing the order throws and says 0 for it. A width
    /// says how many numbers the list holds for each value.
    pub(super) fn sorted(
        &mut self,
        (sort, width): (&str, Option<usize>),
        order: FunctionId,
        element: Type,
        list: &'body Expression,
        by: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let integer = self.context.i64_type();
        let mark = self.kept.len();
        let list = self.value(list)?;
        self.keep(list);
        let by = self.value(by)?;
        // The sort takes the holder of the list, so one that nobody else reads changes in place.
        self.kept.truncate(mark);
        self.keep(by);
        let held = self.context.struct_type(&[by.get_type(), pointer.into()], false);
        let context = self.room(held.into())?;
        let thrown = self.builder.build_struct_gep(held, context, 1, "")?;
        self.builder.build_store(context, by)?;
        self.builder.build_store(thrown, pointer.const_null())?;

        let signature = integer.fn_type(&[pointer.into(); 3], false);
        let asks = self.module.add_function("order", signature, Some(Linkage::Internal));
        let after = self.current()?;
        let [entry, threw, keeps, drops, equal, gives] = ["entry", "threw", "keeps", "drops", "equal", "gives"]
            .map(|name| self.context.append_basic_block(asks, name));
        let missing = || Failure::new("an order takes two values");
        self.builder.position_at_end(entry);
        let order_by = asks.get_nth_param(0).ok_or_else(missing)?.into_pointer_value();
        let mut passed: Vec<BasicMetadataValueEnum<'context>> =
            vec![self.builder.build_load(by.get_type(), order_by, "")?.into()];
        for place in [1, 2] {
            let value = asks.get_nth_param(place).ok_or_else(missing)?.into_pointer_value();
            passed.push(self.load_element(value_type(self.context, element), value)?.into());
        }
        let call = self.builder.build_call(self.program_function(order.0), &passed, "")?;
        let pair = call.try_as_basic_value().basic().ok_or(Failure::new("a function gives no result"))?;
        let pair = pair.into_struct_value();
        let said = self.builder.build_extract_value(pair, 0, "")?;
        let exception = self.builder.build_extract_value(pair, 1, "")?.into_pointer_value();
        let fine = self.builder.build_is_null(exception, "")?;
        self.builder.build_conditional_branch(fine, gives, threw)?;
        self.builder.position_at_end(gives);
        self.builder.build_return(Some(&said))?;
        // The sort goes on after a throw, and the first one is the program's.
        self.builder.position_at_end(threw);
        let slot = self.builder.build_struct_gep(held, order_by, 1, "")?;
        let before = self.builder.build_load(pointer, slot, "")?.into_pointer_value();
        let first = self.builder.build_is_null(before, "")?;
        self.builder.build_conditional_branch(first, keeps, drops)?;
        self.builder.position_at_end(keeps);
        self.builder.build_store(slot, exception)?;
        self.builder.build_unconditional_branch(equal)?;
        self.builder.position_at_end(drops);
        self.release(exception.into())?;
        self.builder.build_unconditional_branch(equal)?;
        self.builder.position_at_end(equal);
        self.builder.build_return(Some(&integer.const_zero()))?;
        self.builder.position_at_end(after);

        let asks = asks.as_global_value().as_pointer_value();
        let (mut takes, mut passed) = (vec![pointer.into(); 3], vec![list.into(), context.into(), asks.into()]);
        if let Some(width) = width {
            takes.push(integer.into());
            passed.push(integer.const_int(width as u64, false).into());
        }
        let sort = self.runtime_function(sort, pointer.fn_type(&takes, false));
        let sorted = self.called(sort, &passed)?;
        self.keep(sorted);
        let exception = self.builder.build_load(pointer, thrown, "")?.into_pointer_value();
        self.rethrow(exception)?;
        self.kept.truncate(mark);
        self.release(by)?;

        Ok(sorted)
    }
}
