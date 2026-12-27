//! A text's `f(...)`, `$object->method(...)` and `Class::method(...)`: a `Closure` that calls what it names with what it
//! is given.

use mago_syntax::cst::Argument;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Identifier;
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
        // Compiled code gives a name as text, and a text as a value of any type.
        let script = self.script;
        let text = |value: &[u8]| {
            let text = mir::Expression::Text(value.to_vec());

            if script { super::boxed(Type::Text, text) } else { text }
        };
        let (symbol, passed) = match partial {
            PartialApplication::Function(call) if takes_all(&call.argument_list) => match call.function {
                Expression::Identifier(name) => {
                    let named = self.named_in_file(expression, name)?;

                    ("sharp_callable", vec![text(&named)])
                }
                held if script => ("sharp_callable", vec![self.value_of(body, held, Type::Mixed)?]),
                _ => return self.refuse(expression, "A closure of a value"),
            },
            PartialApplication::Method(call) if takes_all(&call.argument_list) => {
                let ClassLikeMemberSelector::Identifier(name) = &call.method else {
                    return self.refuse(expression, "A call of a computed method");
                };
                let object = self.value_of(body, call.object, Type::Mixed)?;
                if script {
                    ("sharp_callable", vec![object, text(name.value)])
                } else {
                    ("sharp_callable_method", vec![object, text(name.value), text(self.classes[self.text].full)])
                }
            }
            PartialApplication::StaticMethod(call) if takes_all(&call.argument_list) => {
                let ClassLikeMemberSelector::Identifier(name) = &call.method else {
                    return self.refuse(expression, "A call of a computed method");
                };
                let class = match call.class {
                    Expression::Identifier(class) => self.named_in_file(expression, class)?,
                    Expression::Self_(_) if !script => self.classes[self.text].full.to_vec(),
                    Expression::Static(_) if !script => self.classes[self.class].full.to_vec(),
                    _ => return self.refuse(expression, "A closure of a method of `self`, `static` or `parent`"),
                };
                let holder = match call.class {
                    Expression::Self_(_) => Some(self.text),
                    Expression::Static(_) => Some(self.class),
                    named => self.class_of_name(named).ok(),
                };
                if let Some(holder) = holder.filter(|_| !script) {
                    self.use_class(holder)?;
                }
                if script {
                    ("sharp_callable", vec![text(&[class.as_slice(), b"::", name.value].concat())])
                } else {
                    let holder = super::boxed(Type::Text, text(&class));

                    ("sharp_callable_method", vec![holder, text(name.value), text(self.classes[self.text].full)])
                }
            }
            _ => return self.refuse(expression, "A call that leaves only some arguments"),
        };
        self.raises = true;
        self.computed |= symbol == "sharp_callable_method";

        Ok((mir::Expression::Runtime(symbol, Type::Mixed, passed), Type::Mixed))
    }

    /// `Closure::fromCallable(...)`, which asks the class whose code calls it what it can call.
    pub(super) fn from_callable(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let Expression::Call(Call::StaticMethod(call)) = expression else {
            return Ok(None);
        };
        let (Expression::Identifier(class), ClassLikeMemberSelector::Identifier(method)) = (call.class, &call.method)
        else {
            return Ok(None);
        };
        let closure = super::is_closure(&self.named_in_file(expression, class)?);
        let [Argument::Positional(value)] = call.argument_list.arguments.as_slice() else {
            return Ok(None);
        };
        if !closure || !method.value.eq_ignore_ascii_case(b"fromCallable") || value.ellipsis.is_some() {
            return Ok(None);
        }
        let mut passed = vec![self.value_of(body, value.value, Type::Mixed)?];
        for class in [self.text, self.class] {
            let name = mir::Expression::Text(self.classes[class].full.to_vec());
            passed.push(if self.script { super::boxed(Type::Text, name) } else { name });
        }
        self.raises = true;
        self.computed |= !self.script;

        Ok(Some(mir::Expression::Runtime("sharp_from_callable", Type::Mixed, passed)))
    }

    /// The full name of what the file calls by the name.
    fn named_in_file(&self, node: &Expression<'_>, name: &Identifier<'_>) -> Result<Vec<u8>, Unsupported> {
        let unit = self.classes.get(self.text).and_then(|declared| self.names.get(declared.unit));
        let Some(unit) = unit else {
            return self.refuse(node, "A file that does not parse");
        };

        Ok(full_name(unit, name).to_vec())
    }
}
