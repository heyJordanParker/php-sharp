//! A write of a value the running code already holds, to whatever PHP takes on the left of `=`: what `foreach` gives
//! its targets, and what a destructuring takes apart.

use mago_span::HasSpan;
use mago_syntax::cst::Access;
use mago_syntax::cst::ArrayAccess;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::PropertyAccess;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::UNTOLD;
use super::Value;
use super::boxed;
use super::is_this;
use super::reference;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::MixedOperator;
use crate::mir::Type;

/// Refuses a write of another type to a variable, which has its function written again with it of any type.
pub(super) const CHANGES: &str = "A variable that changes its type";

impl Front<'_> {
    /// The function, written again for each variable it turns out to give more than one type, or to pass where the
    /// reference is kept.
    pub(super) fn retyped(&mut self, class: usize, name: &[u8]) -> Result<mir::Function, Unsupported> {
        self.widened.clear();
        self.unsettled.clear();
        self.kept.clear();
        loop {
            let (called, lambdas) = (self.called.len(), self.lambdas.len());
            let known = self.widened.len() + self.unsettled.len() + self.kept.len();
            let written = self.function(class, name);
            if written.is_ok() || self.widened.len() + self.unsettled.len() + self.kept.len() == known {
                return written;
            }
            self.called.truncate(called);
            self.lambdas.truncate(lambdas);
            self.closures.retain(|place, _| *place < called);
        }
    }

    /// Moves a parameter the function gives another type into a local of any type, which its body reads and writes.
    pub(super) fn widen(&self, body: &mut Body, name: &[u8], statements: &mut Vec<mir::Statement>) {
        let Some(&taken) = body.names.get(name).filter(|_| self.widened.contains(name)) else {
            return;
        };
        let Some(&kind) = body.locals.get(taken.0) else {
            return;
        };
        let local = body.temporary((Type::Mixed, None));
        statements.push(mir::Statement::Set(local, boxed(kind, mir::Expression::Local(taken))));
        body.names.insert(name.to_vec(), local);
    }

    /// The local a `foreach` writes for the target. A target that is no variable is written from a local of its own, by
    /// the statements this appends to `first`.
    pub(super) fn element(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
        first: &mut Vec<mir::Statement>,
    ) -> Result<mir::Local, Unsupported> {
        match target {
            Expression::Variable(Variable::Direct(variable))
                if !is_this(target) && !body.shared.contains_key(variable.name) =>
            {
                self.store(body, target, variable.name, (Type::Mixed, None))
            }
            _ => {
                let held = body.temporary((Type::Mixed, None));
                self.written_to(body, target, mir::Expression::Local(held), first)?;

                Ok(held)
            }
        }
    }

    pub(super) fn assigned(
        &mut self,
        body: &mut Body,
        assignment: &Expression<'_>,
        target: &Expression<'_>,
    ) -> Result<Value, Unsupported> {
        // A variable held by reference keeps its array in a shared place, which a local of its own holds meanwhile.
        if let Some(name) = reference::part_of_shared(body, target) {
            let mut ran = Vec::new();
            let mut found = None;
            self.with_shared(body, name, false, &mut ran, |front, body, ran| {
                let (value, kind) = front.assigned(body, assignment, target)?;
                let class = front.class_of(body, &value);
                let result = body.temporary((kind, class));
                ran.push(mir::Statement::Set(result, value));
                found = Some((result, kind));

                Ok(())
            })?;
            let Some((result, kind)) = found else {
                return self.refuse(target, "An assignment to this inside an expression");
            };

            return Ok((mir::Expression::Around(ran, Box::new(mir::Expression::Local(result)), Vec::new()), kind));
        }
        // An assignment to a place that reading again would run twice gives the value assigned, which is held.
        let appended = match assignment {
            Expression::Assignment(assignment)
                if matches!(assignment.operator, AssignmentOperator::Assign(_)) && gives_value_assigned(target) =>
            {
                Some(assignment.rhs)
            }
            _ => None,
        };
        if appended.is_none() && !read_again(target) {
            return self.refuse(target, "An assignment to this inside an expression");
        }
        let mut ran = Vec::new();
        let mut held = self.hold_indexes(body, target, &mut ran)?;
        if let Some(value) = appended {
            held.push(self.hold(body, value, &mut ran)?);
        }
        ran.push(self.written_effect(body, assignment)?);
        let (value, kind) = self.value(body, appended.unwrap_or(target))?;
        for place in held {
            body.held.remove(&place);
        }

        Ok((mir::Expression::Around(ran, Box::new(value), Vec::new()), kind))
    }

    /// Runs the expression into a local, which every read of it gives until its place is dropped.
    pub(super) fn hold(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        ran: &mut Vec<mir::Statement>,
    ) -> Result<(u32, u32), Unsupported> {
        let (value, kind) = self.value(body, expression)?;
        let class = self.class_of(body, &value);
        let local = body.temporary((kind, class));
        ran.push(mir::Statement::Set(local, value));
        body.held.insert(place_of(expression), (local, kind));

        Ok(place_of(expression))
    }

    /// Holds each key of the target that is not a literal, in PHP's order, so reading the target runs none twice.
    pub(super) fn hold_indexes(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
        ran: &mut Vec<mir::Statement>,
    ) -> Result<Vec<(u32, u32)>, Unsupported> {
        match target {
            Expression::ArrayAccess(access) => {
                let mut held = self.hold_indexes(body, access.array, ran)?;
                if !matches!(access.index, Expression::Literal(_)) && !body.held.contains_key(&place_of(access.index)) {
                    held.push(self.hold(body, access.index, ran)?);
                }

                Ok(held)
            }
            Expression::ArrayAppend(append) => self.hold_indexes(body, append.array, ran),
            Expression::Access(Access::Property(access)) => self.hold_indexes(body, access.object, ran),
            _ => Ok(Vec::new()),
        }
    }

    pub(super) fn coalesce_assigned(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
        value: &Expression<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        if let Expression::Access(held @ Access::Property(access)) = target
            && !matches!(access.property, ClassLikeMemberSelector::Identifier(_))
            && read_again(access.object)
        {
            return self.coalesce_named(body, held, access, value);
        }
        if !read_again(target) {
            return self.refuse(target, "A `??=` to this");
        }
        let mut ran = Vec::new();
        let held = self.hold_indexes(body, target, &mut ran)?;
        let nested = |access: &ArrayAccess<'_>| matches!(access.array, Expression::ArrayAccess(_));
        let missing = match target {
            // An array on the way may not be there, which a quiet read takes.
            Expression::ArrayAccess(access) if nested(access) && !self.script => {
                let Some(found) = self.quiet_read(body, target)? else {
                    return self.refuse(target, "A `??=` to this");
                };

                mir::Expression::IsNull(Box::new(found))
            }
            Expression::ArrayAccess(access) => {
                let array = Box::new(self.value_of(body, access.array, Type::Array)?);
                let key = Box::new(self.value_of(body, access.index, Type::Mixed)?);

                mir::Expression::Unary(mir::Unary::Not, Box::new(mir::Expression::ArrayIsset(array, key)))
            }
            Expression::Variable(Variable::Direct(variable)) if !body.set.contains(variable.name) => {
                mir::Expression::Bool(true)
            }
            // A property nothing was written to takes the value, where a read of it throws.
            Expression::Access(access) if !self.script && !self.loose_property(body, target) => {
                mir::Expression::IsNull(Box::new(self.field_quiet(body, access)?))
            }
            _ => mir::Expression::IsNull(Box::new(self.value_of(body, target, Type::Mixed)?)),
        };
        let then = match self.loose_write(body, target, None, Some(value))? {
            Some(written) => vec![written],
            None => {
                let value = self.value_of(body, value, Type::Mixed)?;
                let mut then = Vec::new();
                self.written_to(body, target, value, &mut then)?;
                then
            }
        };

        for place in held {
            body.held.remove(&place);
        }
        // The property holds a value after it, whether it held one before or took the value.
        if let Expression::Access(Access::Property(access)) = target
            && is_this(access.object)
            && let ClassLikeMemberSelector::Identifier(name) = &access.property
        {
            let id = self.use_class(self.class)?;
            if let Some(index) = self.property_at(id, name.value) {
                body.unset.remove(&index);
            }
        }
        ran.push(mir::Statement::If { condition: missing, then, otherwise: Vec::new() });

        Ok(mir::Statement::If { condition: mir::Expression::Bool(true), then: ran, otherwise: Vec::new() })
    }

    /// `$object->{$name} ??= $value`: the object and the name are each worked out once, and the value is written where
    /// the property holds nothing.
    fn coalesce_named(
        &mut self,
        body: &mut Body,
        held: &Access<'_>,
        access: &PropertyAccess<'_>,
        value: &Expression<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        let Some([given_object, given_name]) = self.named_property(body, access)? else {
            return self.refuse(held, "A `??=` to this");
        };
        let holder = body.temporary((Type::Mixed, None));
        let named = body.temporary((Type::Text, None));
        let (object, name) = (mir::Expression::Local(holder), mir::Expression::Local(named));
        let given = vec![object.clone(), name.clone()];
        let isset = mir::Expression::Runtime("sharp_property_isset", Type::Mixed, given);
        let missing =
            mir::Expression::Unary(mir::Unary::Not, Box::new(mir::Expression::Cast(Type::Bool, Box::new(isset))));
        let value = self.value_of(body, value, Type::Mixed)?;
        let write = mir::Statement::Evaluate(self.property_write(held, object, name, value));
        let then = vec![mir::Statement::If { condition: missing, then: vec![write], otherwise: Vec::new() }];
        let ran = vec![mir::Statement::Set(holder, given_object), mir::Statement::Set(named, given_name)];

        Ok(mir::Statement::If {
            condition: mir::Expression::Bool(true),
            then: [ran, then].concat(),
            otherwise: Vec::new(),
        })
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
            Expression::Variable(Variable::Direct(variable)) if body.shared.contains_key(variable.name) => {
                body.set.insert(variable.name.to_vec());
                let holder = body.shared.get(variable.name).map(|holder| mir::Expression::Local(*holder));
                let given = holder.into_iter().chain([value]).collect();

                mir::Statement::Evaluate(mir::Expression::Runtime("sharp_shared_set", Type::Bool, given))
            }
            Expression::Variable(Variable::Direct(variable)) if !is_this(target) => {
                mir::Statement::Set(self.store(body, target, variable.name, (Type::Mixed, None))?, value)
            }
            Expression::ArrayAccess(_) | Expression::ArrayAppend(_) => {
                if self.written_nested(body, target, value.clone(), written)? {
                    return Ok(());
                }
                let (place, key) = self.write_entry(body, target)?;

                self.entry_written(body, place, key, value)
            }
            // A property of an object whose class is found while the program runs.
            Expression::Access(held @ Access::Property(access)) if self.found_by_name(body, access) => {
                let Some([object, name]) = self.named_property(body, access)? else {
                    return self.refuse(target, "This access");
                };

                mir::Statement::Evaluate(self.property_write(held, object, name, value))
            }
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
                let value = self.checked(property.check, value, UNTOLD);
                // A `set` hook that writes the property settles it, as a plain write does.
                if matches!(access, Access::Property(of) if is_this(of.object)) && self.hook_writes(&property) {
                    body.unset.remove(&index);
                }

                self.property_written(object, class, index, &property, value)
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
            // PHP takes null apart into nulls, with no error.
            let null = mir::Expression::Null(Type::Mixed);
            let given = (mir::Expression::Local(held), Type::Mixed);
            let is_null = self.mixed(node, MixedOperator::Identical, given, (null.clone(), Type::Mixed))?;
            let chosen = mir::Expression::Conditional(
                Box::new(mir::Expression::Cast(Type::Bool, Box::new(is_null.0))),
                Box::new(null),
                Box::new(read),
            );
            self.written_to(body, target, chosen, written)?;
        }

        Ok(())
    }
}

/// Where the expression stands in its file.
pub(super) fn place_of(expression: &Expression<'_>) -> (u32, u32) {
    let span = expression.span();

    (span.start.offset, span.end.offset)
}

/// Whether an assignment to the target gives the value assigned, with no read of the target.
fn gives_value_assigned(target: &Expression<'_>) -> bool {
    match target {
        Expression::ArrayAppend(_) | Expression::List(_) | Expression::Array(_) => true,
        Expression::Access(Access::Property(access)) => {
            !matches!(access.property, ClassLikeMemberSelector::Identifier(_))
        }
        _ => false,
    }
}

/// Whether reading the target once more after writing it, its keys held, runs nothing a second time.
fn read_again(target: &Expression<'_>) -> bool {
    match target {
        Expression::Variable(Variable::Direct(_)) | Expression::Access(Access::StaticProperty(_)) => true,
        Expression::Access(Access::Property(access)) => {
            matches!(access.property, ClassLikeMemberSelector::Identifier(_)) && read_again(access.object)
        }
        Expression::ArrayAccess(access) => read_again(access.array),
        _ => false,
    }
}
