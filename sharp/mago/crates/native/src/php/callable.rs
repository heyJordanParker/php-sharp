//! A text's `f(...)`, `$object->method(...)` and `Class::method(...)`: a `Closure` that calls what it names with what it
//! is given.

use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Identifier;
use mago_syntax::cst::PartialApplication;
use mago_syntax::cst::PartialArgumentList;
use mago_syntax::cst::Pipe;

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
    /// `input |> callable`, a call of the callable with what the left side gives, which runs first.
    pub(super) fn piped(&mut self, body: &mut Body, pipe: &Pipe<'_>) -> Result<Value, Unsupported> {
        let input = self.value_of(body, pipe.input, Type::Mixed)?;
        let held = body.temporary((Type::Mixed, None));
        let callee = self.value_of(body, pipe.callable, Type::Mixed)?;
        let (ran, kind) = self.value_called(pipe.callable, vec![callee, mir::Expression::Local(held)])?;
        let before = vec![mir::Statement::Set(held, input)];
        let after = vec![mir::Statement::Set(held, mir::Expression::Null(Type::Mixed))];

        Ok((mir::Expression::Around(before, Box::new(ran), after), kind))
    }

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
                held => {
                    let value = self.value_of(body, held, Type::Mixed)?;

                    ("sharp_callable_value", vec![value, text(self.classes[self.text].full)])
                }
            },
            PartialApplication::Method(call) if takes_all(&call.argument_list) => {
                let name = self.method_name(body, expression, &call.method)?;
                let object = self.value_of(body, call.object, Type::Mixed)?;
                if script {
                    ("sharp_callable", vec![object, super::boxed(Type::Text, name)])
                } else {
                    ("sharp_callable_method", vec![object, name, text(self.classes[self.text].full)])
                }
            }
            PartialApplication::StaticMethod(call) if takes_all(&call.argument_list) => {
                let name = self.method_name(body, expression, &call.method)?;
                let class = match call.class {
                    Expression::Identifier(class) => self.named_in_file(expression, class)?,
                    Expression::Self_(_) if !script => self.classes[self.class].full.to_vec(),
                    Expression::Static(_) if !script => self.classes[self.class].full.to_vec(),
                    _ => return self.refuse(expression, "A closure of a method of `self`, `static` or `parent`"),
                };
                let holder = match call.class {
                    Expression::Self_(_) => Some(self.class),
                    Expression::Static(_) => Some(self.class),
                    named => self.class_of_name(named).ok(),
                };
                if let Some(holder) = holder.filter(|_| !script) {
                    self.use_class(holder)?;
                }
                if script {
                    let class = mir::Expression::Text([class.as_slice(), b"::"].concat());
                    let joined = mir::Expression::Join(vec![class, name]);

                    ("sharp_callable", vec![super::boxed(Type::Text, joined)])
                } else {
                    let holder = super::boxed(Type::Text, text(&class));

                    ("sharp_callable_method", vec![holder, name, text(self.classes[self.class].full)])
                }
            }
            _ => return self.refuse(expression, "A call that leaves only some arguments"),
        };
        self.raises = true;
        self.computed |= matches!(symbol, "sharp_callable_method" | "sharp_callable_value");

        Ok((mir::Expression::Runtime(symbol, Type::Mixed, passed), Type::Mixed))
    }

    /// The name a call of a method gives, as text: a word, or what an expression makes while the program runs.
    fn method_name(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        selector: &ClassLikeMemberSelector<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let variable;
        let written = match selector {
            ClassLikeMemberSelector::Identifier(name) => {
                let text = mir::Expression::Text(name.value.to_vec());

                return Ok(text);
            }
            ClassLikeMemberSelector::Expression(braced) => braced.expression,
            ClassLikeMemberSelector::Variable(held) => {
                variable = Expression::Variable(held.clone());
                &variable
            }
            _ => return self.refuse(expression, "A call of a computed method"),
        };
        self.computed = true;
        let name = self.value_of(body, written, Type::Text)?;

        Ok(name)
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
