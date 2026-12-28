//! A `new`, a call and a static call of a class plain PHP declares, which the PHP compiler writes and the program
//! finds by its name, as a `.sharp` program declares it with an `extern` line (spec section 29).

use mago_names::binding::Binding;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::Call;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Instantiation;
use mago_word::word;

use super::Body;
use super::Concrete;
use super::Front;
use super::Unsupported;
use crate::mir;
use crate::mir::Type;

impl<'program> Front<'program, '_> {
    /// Whether plain PHP of a package declares the class, which the checker reads from the package's source.
    fn is_plain(&self, body: &Body<'_>, class: &[u8]) -> bool {
        if body.tables.templates.contains_key(class) {
            return false;
        }
        let key = self.codebase.class_key(word(class));

        self.codebase.get_class_like(key).is_some_and(|found| !found.flags.is_sharp() && !found.flags.is_built_in())
    }

    /// The classes of plain PHP that the program makes, and the methods of each it calls, which a method named
    /// `new` stands for where it only makes one.
    fn plain_called(&self, class: &[u8], method: &[u8]) {
        self.plain.borrow_mut().insert((class.to_vec(), method.to_vec()));
    }

    /// The values a call by name passes: each argument as one of any type.
    fn plain_arguments(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        arguments: &ArgumentList<'program>,
    ) -> Result<Vec<mir::Expression>, Unsupported> {
        let mut values = Vec::new();
        for argument in &arguments.arguments {
            let Argument::Positional(argument) = argument else {
                return self.refuse(expression, "A named argument to a class of plain PHP");
            };
            if argument.ellipsis.is_some() {
                return self.refuse(expression, "A spread argument to a class of plain PHP");
            }
            values.push(self.expression_as(body, argument.value, Some(Type::Mixed))?);
        }

        Ok(values)
    }

    /// `new` of a class plain PHP declares, or none when the program declares it.
    pub(super) fn plain_new(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        instantiation: &Instantiation<'program>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let Some(instance) = self.class_of(body, expression) else {
            return Ok(None);
        };
        if !self.is_plain(body, &instance.class) {
            return Ok(None);
        }
        let mut values = vec![mir::Expression::Text(instance.class.clone())];
        if let Some(arguments) = &instantiation.argument_list {
            values.extend(self.plain_arguments(body, expression, arguments)?);
        }
        self.plain_called(&instance.class, b"");
        let made = mir::Expression::Runtime("sharp_new", Type::Mixed, values);

        Ok(Some(mir::Expression::Unboxed(Type::Object, Box::new(made))))
    }

    /// The call of `name` on the object, or on the class `object` names, when plain PHP declares the class.
    pub(super) fn plain_call(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        object: Option<&Expression<'program>>,
        receiver: Option<mir::Expression>,
        name: &[u8],
        arguments: &ArgumentList<'program>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let Some(object) = object else {
            return Ok(None);
        };
        let named = match object.unparenthesized() {
            Expression::ConstantAccess(held)
                if matches!(self.checked.names().binding(&held.name), Some(Binding::Class)) =>
            {
                Some(self.checked.names().get(&held.name).to_ascii_lowercase())
            }
            _ => None,
        };
        let class = match &named {
            Some(class) => class.clone(),
            None => match self.class_of(body, object) {
                Some(instance) => instance.class,
                None => return Ok(None),
            },
        };
        if !self.is_plain(body, &class) {
            return Ok(None);
        }
        let mut values = Vec::new();
        let called = if named.is_some() {
            values.push(mir::Expression::Text(class.clone()));
            values.push(mir::Expression::Text(name.to_vec()));
            values.extend(self.plain_arguments(body, expression, arguments)?);

            mir::Expression::Runtime("sharp_call_static", Type::Mixed, values)
        } else {
            let held = match receiver {
                Some(receiver) => receiver,
                None => self.expression(body, object)?,
            };
            values.push(mir::Expression::Boxed(Type::Object, Box::new(held)));
            values.extend(self.plain_arguments(body, expression, arguments)?);

            mir::Expression::Named(Box::new(mir::Expression::Text(name.to_vec())), values)
        };
        self.plain_called(&class, name);
        if self.plain_gives(body, expression) == Some(Type::Object) {
            return Ok(Some(mir::Expression::Unboxed(Type::Object, Box::new(called))));
        }

        Ok(Some(called))
    }

    /// The type of the value a call of a method of plain PHP gives: an object where the checker says it is one, and
    /// else one of any type, which plain PHP's arrays and scalars are, since `is` and `as` tell what they hold.
    pub(super) fn plain_gives(&self, body: &Body<'_>, expression: &Expression<'program>) -> Option<Type> {
        let Expression::Call(Call::Method(call)) = expression.unparenthesized() else {
            return None;
        };
        let class = match call.object.unparenthesized() {
            Expression::ConstantAccess(held)
                if matches!(self.checked.names().binding(&held.name), Some(Binding::Class)) =>
            {
                self.checked.names().get(&held.name).to_ascii_lowercase()
            }
            object => self.class_of(body, object)?.class,
        };
        if !self.is_plain(body, &class) {
            return None;
        }
        let found = self.checked.types().expression_type(expression);

        Some(match self.concrete(found, body.arguments) {
            Some(Concrete::Object(_)) => Type::Object,
            _ => Type::Mixed,
        })
    }
}
