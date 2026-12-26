//! A typed property the constructor may leave unset, which holds nothing until its first write, as PHP's does. An
//! object or a `string` property says so itself: it is a null pointer.

use std::rc::Rc;

use mago_syntax::cst::Access;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Statement;

use super::Body;
use super::CONSTRUCTOR;
use super::Field;
use super::Front;
use super::is_this;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

/// The class of the runtime whose `of` throws what PHP does for a read of an unset property.
const THROWER: &[u8] = b"SharpUninitialized";

/// The name of the property the expression reads of `$this`.
fn of_this<'node>(expression: &'node Expression<'node>) -> Option<&'node [u8]> {
    let Expression::Access(Access::Property(access)) = expression else {
        return None;
    };
    let ClassLikeMemberSelector::Identifier(name) = &access.property else {
        return None;
    };

    is_this(access.object).then_some(name.value)
}

impl<'program> Front<'program> {
    /// Whether the property may hold nothing: it has no default, its class's constructor writes it in no statement of
    /// its own, and its type leaves a null pointer to say so.
    pub(super) fn may_be_unset(&self, field: &Field<'_>) -> bool {
        if field.default.is_some() || !matches!(field.kind.0, Type::Text | Type::Object) {
            return false;
        }
        let Some(class) = self.class_named(field.declared_by) else {
            return false;
        };
        let Some(constructor) = self.find_method(class, CONSTRUCTOR) else {
            return true;
        };
        let promoted = |parameter: &&mago_syntax::cst::FunctionLikeParameter<'_>| {
            parameter.modifiers.iter().next().is_some() && parameter.variable.name.get(1..) == Some(field.name)
        };
        if constructor.parameter_list.parameters.iter().any(|parameter| promoted(&parameter)) {
            return false;
        }
        let MethodBody::Concrete(block) = &constructor.body else {
            return true;
        };

        !block.statements.iter().any(|statement| {
            matches!(statement, Statement::Expression(statement)
                if matches!(statement.expression, Expression::Assignment(assignment)
                    if of_this(assignment.lhs) == Some(field.name)))
        })
    }

    /// What a read of each such property throws, by its place.
    pub(super) fn unset_places(&self, fields: &[Rc<Field<'program>>]) -> Vec<(usize, String)> {
        let unset = fields.iter().enumerate().filter(|(_, field)| self.may_be_unset(field));
        unset
            .map(|(index, field)| {
                let name = String::from_utf8_lossy(&named(field)).into_owned();

                (index, format!("Typed property {name} must not be accessed before initialization"))
            })
            .collect()
    }

    /// The value of the property, which throws PHP's `Error` where nothing was written to it.
    pub(super) fn field_read(
        &mut self,
        body: &mut Body,
        object: mir::Expression,
        class: mir::ClassId,
        index: usize,
        field: &Field<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let read = |object| mir::Expression::Field(Box::new(object), class, index);
        if matches!(object, mir::Expression::Statics(_)) || !self.may_be_unset(field) {
            return Ok(read(object));
        }
        let Some(thrower) = self.class_named(THROWER) else {
            return Err(self.unsupported("A read of a property that may be unset"));
        };
        let held = body.temporary((Type::Object, Some(self.used[class.0].declared)));
        let local = mir::Expression::Local(held);
        let thrown = vec![mir::Expression::Text(named(field))];
        let thrown = mir::Expression::Call(self.function_of(thrower, b"of"), thrown);
        let written = mir::Expression::IsWritten(Box::new(local.clone()), class, index);
        let check = mir::Statement::If {
            condition: written,
            then: Vec::new(),
            otherwise: vec![mir::Statement::Evaluate(thrown)],
        };
        let before = vec![mir::Statement::Set(held, object), check];

        Ok(mir::Expression::Around(before, Box::new(read(local)), Vec::new()))
    }

    /// `unset($this->name)` of such a property, which holds nothing after it.
    pub(super) fn field_unset(
        &mut self,
        body: &Body,
        value: &Expression<'_>,
    ) -> Result<Option<mir::Statement>, Unsupported> {
        let Some(name) = of_this(value) else {
            return Ok(None);
        };
        if !body.names.contains_key(b"$this".as_slice()) {
            return Ok(None);
        }
        let id = self.use_class(self.class)?;
        let found = self.used[id.0].properties.iter().position(|field| field.name == name);
        let Some(index) = found.filter(|index| self.may_be_unset(&self.used[id.0].properties[*index])) else {
            return Ok(None);
        };
        let kind = self.used[id.0].properties[index].kind.0;
        let this = Box::new(mir::Expression::Local(body.this()));
        let unset = mir::Expression::SetField(this, id, index, Box::new(mir::Expression::Null(kind)));

        Ok(Some(mir::Statement::Evaluate(unset)))
    }
}

/// The property as PHP's messages write it, `Class::$name`.
fn named(field: &Field<'_>) -> Vec<u8> {
    [field.declared_by, b"::$", field.name].concat()
}
