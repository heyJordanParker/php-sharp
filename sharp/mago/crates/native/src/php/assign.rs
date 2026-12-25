//! A write of a value the running code already holds, to whatever PHP takes on the left of `=`: what `foreach` gives
//! its targets, and what a destructuring takes apart.

use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::UNTOLD;
use super::is_this;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

impl Front<'_> {
    /// The local a `foreach` writes for the target. A target that is no variable is written from a local of its own, by
    /// the statements this appends to `first`.
    pub(super) fn element(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
        first: &mut Vec<mir::Statement>,
    ) -> Result<mir::Local, Unsupported> {
        match target {
            Expression::Variable(Variable::Direct(variable)) if !is_this(target) => {
                self.store(body, target, variable.name, (Type::Mixed, None))
            }
            _ => {
                let held = body.temporary((Type::Mixed, None));
                self.written_to(body, target, mir::Expression::Local(held), first)?;

                Ok(held)
            }
        }
    }

    /// `[$a, $b] = $value` as one statement.
    pub(super) fn destructuring(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
        value: &Expression<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        let value = self.value_of(body, value, Type::Mixed)?;
        let mut then = Vec::new();
        self.written_to(body, target, value, &mut then)?;

        Ok(mir::Statement::If { condition: mir::Expression::Bool(true), then, otherwise: Vec::new() })
    }

    /// Writes a value of any type to the target.
    pub(super) fn written_to(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
        value: mir::Expression,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let statement = match target {
            Expression::Variable(Variable::Direct(variable)) if !is_this(target) => {
                mir::Statement::Set(self.store(body, target, variable.name, (Type::Mixed, None))?, value)
            }
            Expression::ArrayAccess(_) | Expression::ArrayAppend(_) => match self.write_entry(body, target)? {
                (array, Some(key)) => mir::Statement::ArraySet(array, key, value),
                (array, None) => mir::Statement::ArrayPush(array, value),
            },
            Expression::Access(access) => {
                let (object, class, index, property) = self.property(body, access)?;
                let value = match property.kind {
                    (Type::Mixed, _) => value,
                    (Type::Object, Some(wanted)) => self.instance(wanted, value, UNTOLD)?,
                    (kind, _) => match self.mask_of(kind) {
                        Some(mask) => mir::Expression::Cast(kind, Box::new(self.check(mask, value, UNTOLD))),
                        None => return self.refuse(target, "A value of another type than its place"),
                    },
                };
                let value = Box::new(self.checked(property.check, value, UNTOLD));

                mir::Statement::Evaluate(mir::Expression::SetField(Box::new(object), class, index, value))
            }
            Expression::List(list) => return self.taken_apart(body, target, list.elements.iter(), value, written),
            Expression::Array(array) => return self.taken_apart(body, target, array.elements.iter(), value, written),
            _ => return self.refuse(target, "A write to anything but a variable, a property or an array"),
        };
        written.push(statement);

        Ok(())
    }

    /// Writes each entry of the array to the target at its place or its key.
    fn taken_apart<'argument>(
        &mut self,
        body: &mut Body,
        node: &Expression<'_>,
        elements: impl Iterator<Item = &'argument ArrayElement<'argument>>,
        value: mir::Expression,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let held = body.temporary((Type::Mixed, None));
        written.push(mir::Statement::Set(held, value));
        for (place, element) in elements.enumerate() {
            let (key, target) = match element {
                ArrayElement::Value(element) => {
                    let place = mir::Expression::Int(i64::try_from(place).unwrap_or(i64::MAX));

                    (super::boxed(Type::Int, place), element.value)
                }
                ArrayElement::KeyValue(element) => (self.value_of(body, element.key, Type::Mixed)?, element.value),
                ArrayElement::Missing(_) => continue,
                ArrayElement::Variadic(_) => return self.refuse(node, "A spread into a destructuring"),
            };
            let checked = self.check(super::ARRAY, mir::Expression::Local(held), UNTOLD);
            let array = mir::Expression::Cast(Type::Array, Box::new(checked));
            let read = mir::Expression::ArrayGet(Box::new(array), Box::new(key));
            self.written_to(body, target, read, written)?;
        }

        Ok(())
    }
}
