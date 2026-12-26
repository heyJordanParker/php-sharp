//! A text's `f(...)`, `$object->method(...)` and `Class::method(...)`: a `Closure` that calls what it names with what it
//! is given.

use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::PartialApplication;
use mago_syntax::cst::PartialArgumentList;

use super::Body;
use super::Front;
use super::Value;
use super::full_name;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

/// Whether the arguments are `(...)`, which leaves every one for the call of the closure.
fn takes_all(list: &PartialArgumentList<'_>) -> bool {
    list.is_first_class_callable()
}

impl Front<'_> {
    pub(super) fn callable(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        partial: &PartialApplication<'_>,
    ) -> Result<Value, Unsupported> {
        let text = |value: &[u8]| super::boxed(Type::Text, mir::Expression::Text(value.to_vec()));
        let passed = match partial {
            PartialApplication::Function(call) if takes_all(&call.argument_list) => match call.function {
                Expression::Identifier(name) => {
                    let unit = self.classes.get(self.text).and_then(|declared| self.names.get(declared.unit));
                    let Some(unit) = unit else {
                        return self.refuse(expression, "A file that does not parse");
                    };
                    let named = full_name(unit, name);
                    // Compiled code gives the name as text, and a text as a value of any type.
                    if self.script { vec![text(named)] } else { vec![mir::Expression::Text(named.to_vec())] }
                }
                held => vec![self.value_of(body, held, Type::Mixed)?],
            },
            PartialApplication::Method(call) if takes_all(&call.argument_list) => {
                let ClassLikeMemberSelector::Identifier(name) = &call.method else {
                    return self.refuse(expression, "A call of a computed method");
                };
                vec![self.value_of(body, call.object, Type::Mixed)?, text(name.value)]
            }
            PartialApplication::StaticMethod(call) if takes_all(&call.argument_list) => {
                let ClassLikeMemberSelector::Identifier(name) = &call.method else {
                    return self.refuse(expression, "A call of a computed method");
                };
                let Expression::Identifier(class) = call.class else {
                    return self.refuse(expression, "A closure of a method of `self`, `static` or `parent`");
                };
                let unit = self.classes.get(self.text).and_then(|declared| self.names.get(declared.unit));
                let Some(unit) = unit else {
                    return self.refuse(expression, "A file that does not parse");
                };
                vec![text(&[full_name(unit, class), b"::", name.value].concat())]
            }
            _ => return self.refuse(expression, "A call that leaves only some arguments"),
        };
        self.raises = true;

        Ok((mir::Expression::Runtime("sharp_callable", Type::Mixed, passed), Type::Mixed))
    }
}
