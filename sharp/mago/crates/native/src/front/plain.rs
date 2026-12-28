//! A `new`, a call and a static call of a class plain PHP declares, which the PHP compiler writes and the program
//! finds by its name, as a `.sharp` program declares it with an `extern` line (spec section 29).

use mago_names::binding::Binding;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Instantiation;
use mago_word::word;

use super::Body;
use super::Concrete;
use super::Front;
use super::Unsupported;
use super::table_answer;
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
        let below = body.tables.plain_base(&class).map(|plain| plain.name.clone());
        if below.is_none() && !self.is_plain(body, &class) {
            return Ok(None);
        }
        let mut values = Vec::new();
        let called = if let Some(parent) = below {
            let held = match receiver {
                Some(receiver) => receiver,
                None => self.expression(body, object)?,
            };
            self.plain.borrow_mut().insert((parent.clone(), name.to_vec()));
            values.extend([mir::Expression::Text(parent), mir::Expression::Text(name.to_vec()), held]);
            values.extend(self.plain_arguments(body, expression, arguments)?);

            mir::Expression::Runtime("link call", Type::Mixed, values)
        } else if named.is_some() {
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
        if below_is_none(&called) {
            self.plain_called(&class, name);
        }
        let found = self.checked.types().expression_type(expression);
        if let Some(Concrete::Object(_)) = self.concrete(found, body.arguments) {
            return Ok(Some(mir::Expression::Unboxed(Type::Object, Box::new(called))));
        }
        let (kind, answer) = self.table_kind(body, expression);

        Ok(Some(table_answer(body, name, called, kind, answer)))
    }
}

/// Whether the call is the one of the runtime's names, not one the link joins.
fn below_is_none(called: &mir::Expression) -> bool {
    !matches!(called, mir::Expression::Runtime("link call", ..))
}
