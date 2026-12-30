//! A class a text names by an expression, which the program finds while it runs.

use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::ClassConstantAccess;
use mago_syntax::cst::ClassLikeConstantSelector;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::StaticMethodCall;

use super::Body;
use super::Front;
use super::Value;
use crate::front::Unsupported;
use crate::mir;

/// Whether the class before a `::` is what a value holds, as in `$class::make()`.
pub(super) fn held_by_value(class: &Expression<'_>) -> bool {
    !matches!(class, Expression::Identifier(_) | Expression::Self_(_) | Expression::Static(_) | Expression::Parent(_))
}

/// Whether the access is `::class` of a value, as `$error::class`.
pub(super) fn asks_class_of_value(access: &ClassConstantAccess<'_>) -> bool {
    held_by_value(access.class)
        && matches!(&access.constant, ClassLikeConstantSelector::Identifier(name)
        if name.value.eq_ignore_ascii_case(b"class"))
}

impl Front<'_> {
    /// `$class::method()`, whose class is a name or an object the value holds.
    pub(super) fn computed_static_call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        call: &StaticMethodCall<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let class = self.value_of(body, call.class, mir::Type::Mixed)?;
        let method = match &call.method {
            ClassLikeMemberSelector::Identifier(name) => {
                super::boxed(mir::Type::Text, mir::Expression::Text(name.value.to_vec()))
            }
            ClassLikeMemberSelector::Variable(variable) => {
                let name = Expression::Variable(variable.clone());
                self.value_of(body, &name, mir::Type::Mixed)?
            }
            _ => return self.refuse(expression, "A call of a computed method"),
        };
        if super::parameters::spreads(call.argument_list.arguments.as_slice()) {
            let pair = [class, method].map(mir::Item::Next);
            let pair = super::boxed(mir::Type::Array, mir::Expression::ArrayOf(pair.into()));
            return self.spread_call(body, pair, call.argument_list.arguments.as_slice());
        }
        // A compiled program calls the pair the way it calls any value that names a method.
        if !self.script {
            let pair = [class, method].map(mir::Item::Next);
            let callee = super::boxed(mir::Type::Array, mir::Expression::ArrayOf(pair.into()));
            let mut passed = vec![callee];
            for argument in self.arguments(call.argument_list.arguments.as_slice())? {
                passed.push(self.value_of(body, argument, mir::Type::Mixed)?);
            }
            // A class a value names may be any class of the program, so each has its tables.
            (self.runs_text, self.raises, self.reflects) = (true, true, true);

            return Ok(self.located(expression, mir::Expression::Runtime("sharp_call_value", mir::Type::Mixed, passed)));
        }
        let mut passed = vec![class, method];
        for argument in self.arguments(call.argument_list.arguments.as_slice())? {
            passed.push(self.value_of(body, argument, mir::Type::Mixed)?);
        }

        Ok(self.located(expression, mir::Expression::Runtime("sharp_call_computed", mir::Type::Mixed, passed)))
    }

    /// `self::$method()` and `static::{'name'.$part}()` in a static method, which call the class's static method the
    /// name gives.
    pub(super) fn computed_self_call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        class: usize,
        selector: &ClassLikeMemberSelector<'_>,
        list: &ArgumentList<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let variable;
        let named = match selector {
            ClassLikeMemberSelector::Variable(held) => {
                variable = Expression::Variable(held.clone());
                &variable
            }
            ClassLikeMemberSelector::Expression(braced) => braced.expression,
            _ => return self.refuse(expression, "A call of a computed method"),
        };
        let arguments = list.arguments.as_slice();
        if self.script || body.names.contains_key(b"$this".as_slice()) || super::parameters::spreads(arguments) {
            return self.refuse(expression, "A call of a computed method");
        }
        let method = self.value_of(body, named, mir::Type::Mixed)?;
        let class = self.classes[class].full.to_vec();
        let class = super::boxed(mir::Type::Text, mir::Expression::Text(class));
        let pair = [class, method].map(mir::Item::Next);
        let callee = super::boxed(mir::Type::Array, mir::Expression::ArrayOf(pair.into()));
        let mut passed = vec![callee];
        for argument in self.arguments(arguments)? {
            passed.push(self.value_of(body, argument, mir::Type::Mixed)?);
        }
        (self.runs_text, self.raises, self.reflects) = (true, true, true);

        Ok(self.located(expression, mir::Expression::Runtime("sharp_call_value", mir::Type::Mixed, passed)))
    }

    pub(super) fn class_of_value(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        value: &Expression<'_>,
    ) -> Result<Value, Unsupported> {
        // A package's compiled code calls the function by its row, and a script by its name.
        if !self.script {
            return self.library_call(body, expression, b"get_class", &[value]);
        }
        let line = self.line_of(expression).to_string();
        let site = [b"get_class".as_slice(), self.file.as_bytes(), line.as_bytes()];

        self.named_call(body, "sharp_call_function", &site, &[value])
    }
}
