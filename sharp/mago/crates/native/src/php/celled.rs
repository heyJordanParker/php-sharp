//! `$this->name[] = $value` and the like, where the property holds a shared value: a local holds the property's array
//! while the write runs, and the shared value is then given what the local holds.

use mago_syntax::cst::Access;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;

use super::Body;
use super::Front;
use super::Unsupported;
use super::assign::place_of;
use super::boxed;
use super::loose_part::property_written;
use super::reference::calls;
use crate::mir;
use crate::mir::Type;

impl Front<'_> {
    /// The property under the entry the expression writes, when some `&` binds a property of that name.
    pub(super) fn written_in_celled_part<'held, 'tree>(
        &self,
        expression: &'held Expression<'tree>,
    ) -> Option<&'held Expression<'tree>> {
        property_written(expression).filter(|property| {
            matches!(property, Expression::Access(Access::Property(access))
                if matches!(&access.property, ClassLikeMemberSelector::Identifier(name) if self.bound_named(name.value)))
        })
    }

    pub(super) fn write_celled_part(
        &mut self,
        body: &mut Body,
        property: &Expression<'_>,
        expression: &Expression<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let Expression::Access(held @ Access::Property(_)) = property else {
            return self.refuse(property, "This access");
        };
        let (object, class, index, field) = self.property(body, held)?;
        if !self.celled(&field) {
            written.push(self.written_effect(body, expression)?);

            return Ok(());
        }
        if !matches!(field.kind.0, Type::Array | Type::Mixed) || body.unset.contains(&index) {
            return self.refuse(property, "A write into what may not be an array");
        }
        let owner = body.temporary((Type::Object, Some(self.used[class.0].declared)));
        written.push(mir::Statement::Set(owner, object));
        let cell = || mir::Expression::Field(Box::new(mir::Expression::Local(owner)), class, index);
        let shared = |symbol, kind, given| mir::Expression::Runtime(symbol, kind, given);
        let local = body.temporary((field.kind.0, None));
        let taken = shared("sharp_shared_get", Type::Mixed, vec![cell()]);
        written.push(mir::Statement::Set(local, mir::Expression::Cast(field.kind.0, Box::new(taken))));
        // With the local its only holder the write copies nothing. Code a call runs must still see the value.
        if !calls(Node::Expression(expression)) {
            let given = vec![cell(), mir::Expression::Null(Type::Mixed)];
            written.push(mir::Statement::Evaluate(shared("sharp_shared_set", Type::Bool, given)));
        }
        let place = place_of(property);
        body.held.insert(place, (local, field.kind.0));
        let effect = self.written_effect(body, expression);
        body.held.remove(&place);
        written.push(effect?);
        let value = boxed(field.kind.0, mir::Expression::Local(local));
        written.push(mir::Statement::Evaluate(shared("sharp_shared_set", Type::Bool, vec![cell(), value])));

        Ok(())
    }
}
