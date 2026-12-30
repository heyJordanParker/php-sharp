//! `$object->name[] = $value` and the like, where only the running program knows the object's class: a local holds the
//! property's array while the write runs, and the property is then given what the local holds.

use mago_syntax::cst::Access;
use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Unsupported;
use super::assign::place_of;
use super::boxed;
use crate::mir;
use crate::mir::Type;

/// The property under the entry the expression writes, at any depth.
pub(super) fn property_written<'held, 'tree>(expression: &'held Expression<'tree>) -> Option<&'held Expression<'tree>> {
    let mut held = match expression {
        Expression::Assignment(assignment) => assignment.lhs,
        Expression::UnaryPostfix(unary) => unary.operand,
        Expression::UnaryPrefix(unary) if unary.operator.is_increment_or_decrement() => unary.operand,
        _ => return None,
    };
    let mut entry = false;
    loop {
        held = match held {
            Expression::ArrayAccess(access) => access.array,
            Expression::ArrayAppend(append) => append.array,
            Expression::Access(Access::Property(_)) if entry => return Some(held),
            _ => return None,
        };
        entry = true;
    }
}

impl Front<'_> {
    /// The property of an object of no known class whose array the expression writes an entry of.
    pub(super) fn written_in_loose_part<'held, 'tree>(
        &self,
        body: &Body,
        expression: &'held Expression<'tree>,
    ) -> Option<&'held Expression<'tree>> {
        property_written(expression).filter(|property| {
            let Expression::Access(Access::Property(access)) = property else {
                return false;
            };

            !self.script && self.loose(body, access.object) && !self.hooked(access) && !self.overloaded(body, access)
        })
    }

    pub(super) fn write_loose_part(
        &mut self,
        body: &mut Body,
        property: &Expression<'_>,
        expression: &Expression<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let Expression::Access(held @ Access::Property(access)) = property else {
            return self.refuse(property, "This access");
        };
        let Some([object, name]) = self.named_property(body, access)? else {
            return self.refuse(property, "This access");
        };
        // The object and the name are each worked out once.
        let holder = body.temporary((Type::Mixed, None));
        written.push(mir::Statement::Set(holder, object));
        let named = body.temporary((Type::Text, None));
        written.push(mir::Statement::Set(named, name));
        let (object, name) = (mir::Expression::Local(holder), mir::Expression::Local(named));
        // A property that is null holds no entry yet, which the write makes with no warning.
        let set = mir::Expression::Runtime("sharp_property_isset", Type::Mixed, vec![object.clone(), name.clone()]);
        let value = mir::Expression::Conditional(
            Box::new(mir::Expression::Cast(Type::Bool, Box::new(set))),
            Box::new(self.property_read(object.clone(), name.clone(), held)),
            Box::new(mir::Expression::Null(Type::Mixed)),
        );
        let local = body.temporary((Type::Mixed, None));
        written.push(mir::Statement::Set(local, value));
        let place = place_of(property);
        body.held.insert(place, (local, Type::Mixed));
        let effect = self.written_effect(body, expression);
        body.held.remove(&place);
        written.push(effect?);
        let value = boxed(Type::Mixed, mir::Expression::Local(local));
        let write = self.property_write(held, object, name, value);
        written.push(mir::Statement::Evaluate(write));

        Ok(())
    }
}
