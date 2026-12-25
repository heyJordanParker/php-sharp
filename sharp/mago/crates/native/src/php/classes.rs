//! PHP's built-in classes, and the properties of an object the program doesn't hold by its class.

use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Foreach;
use mago_syntax::cst::ForeachTarget;
use mago_syntax::cst::Instantiation;
use mago_syntax::cst::PropertyAccess;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::Value;
use super::full_name;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

/// Whether a declared type or a `new` names PHP's `stdClass`.
pub(super) fn is_std_class(name: &[u8]) -> bool {
    name.strip_prefix(b"\\").unwrap_or(name).eq_ignore_ascii_case(b"stdClass")
}

impl Front<'_> {
    /// `new` of a built-in class that no file declares in its place.
    pub(super) fn built_in_new(
        &mut self,
        body: &mut Body,
        new: &Instantiation<'_>,
    ) -> Result<Option<Value>, Unsupported> {
        let Expression::Identifier(name) = new.class else {
            return Ok(None);
        };
        let Some(unit) = self.classes.get(self.text).and_then(|declared| self.names.get(declared.unit)) else {
            return Ok(None);
        };
        let full = full_name(unit, name);
        if !is_std_class(full) || self.class_at(name).is_some() {
            return Ok(None);
        }
        let written = new.argument_list.as_ref().map_or(&[][..], |list| list.arguments.as_slice());
        // PHP runs each argument in the order written and reads none.
        let mut arguments = Vec::with_capacity(written.len());
        for argument in written {
            let (value, kind) = self.value(body, argument.value())?;
            arguments.push(match argument {
                Argument::Positional(positional) if positional.ellipsis.is_some() => {
                    self.raises = true;
                    mir::Expression::Runtime("sharp_unpack", Type::Mixed, vec![super::boxed(kind, value)])
                }
                _ => value,
            });
        }
        let made = mir::Expression::Runtime("sharp_std_class_new", Type::Mixed, Vec::new());
        let made = arguments
            .into_iter()
            .rev()
            .fold(made, |made, argument| mir::Expression::Then(Box::new(argument), Box::new(made)));

        Ok(Some((made, Type::Mixed)))
    }

    /// Whether the expression holds a value of any type, so the program finds its property by name while it runs.
    fn loose(&self, body: &Body, expression: &Expression<'_>) -> bool {
        match expression {
            Expression::Variable(Variable::Direct(variable)) => {
                let held = body.names.get(variable.name).and_then(|local| body.locals.get(local.0));
                variable.name != b"$this" && (self.dynamic() || held == Some(&Type::Mixed))
            }
            Expression::Access(Access::Property(access)) => self.loose(body, access.object),
            Expression::ArrayAccess(_) => true,
            _ => false,
        }
    }

    /// Whether the expression is a property that the program finds while it runs.
    pub(super) fn loose_property(&self, body: &Body, expression: &Expression<'_>) -> bool {
        matches!(expression, Expression::Access(Access::Property(access))
            if matches!(access.property, ClassLikeMemberSelector::Identifier(_)) && self.loose(body, access.object))
    }

    /// PHP's `isset` of properties of values of any type.
    pub(super) fn loose_isset<'argument>(
        &mut self,
        body: &mut Body,
        values: impl Iterator<Item = &'argument Expression<'argument>>,
    ) -> Result<mir::Expression, Unsupported> {
        let mut all = None;
        for value in values {
            let Expression::Access(Access::Property(access)) = value else {
                continue;
            };
            let Some(passed) = self.named_property(body, access)? else {
                continue;
            };
            let held = mir::Expression::Runtime("sharp_property_isset", Type::Mixed, passed.into());
            let set = mir::Expression::Cast(Type::Bool, Box::new(held));
            all = Some(match all {
                Some(before) => mir::Expression::And(Box::new(before), Box::new(set)),
                None => set,
            });
        }

        Ok(all.unwrap_or(mir::Expression::Bool(true)))
    }

    /// PHP's `unset` of a property of a value of any type.
    pub(super) fn loose_unset(
        &mut self,
        body: &mut Body,
        value: &Expression<'_>,
    ) -> Result<Option<mir::Statement>, Unsupported> {
        let Expression::Access(Access::Property(access)) = value else {
            return Ok(None);
        };
        let held = self.named_property(body, access)?;

        Ok(held.map(|passed| {
            let unset = mir::Expression::Runtime("sharp_property_unset", Type::Mixed, passed.into());
            mir::Statement::Evaluate(unset)
        }))
    }

    /// The array a runtime function makes of a value of any type.
    fn runtime_array(&self, symbol: &'static str, value: mir::Expression) -> mir::Expression {
        let made = mir::Expression::Runtime(symbol, Type::Mixed, vec![value]);
        let mask = self.mask_of(Type::Array).unwrap_or_default();

        let checked = mir::Expression::Checked(mask, Box::new(made), super::UNTOLD.to_vec(), Vec::new());

        mir::Expression::Cast(Type::Array, Box::new(checked))
    }

    /// The statements of a `foreach` over a value of any type, or none where the loop runs over an array the program
    /// holds by its type. It reads each entry from the value as the loop reaches it.
    pub(super) fn loose_each(
        &mut self,
        body: &mut Body,
        each: &Foreach<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<bool, Unsupported> {
        if !self.loose(body, each.expression) {
            return Ok(false);
        }
        let subject = self.value_of(body, each.expression, Type::Mixed)?;
        let held = body.temporary((Type::Mixed, None));
        let at = body.temporary((Type::Int, None));
        written.push(mir::Statement::Set(held, subject));
        let entry = |symbol: &'static str, at: mir::Expression| {
            let at = super::boxed(Type::Int, at);
            mir::Expression::Runtime(symbol, Type::Mixed, vec![mir::Expression::Local(held), at])
        };
        let file = mir::Expression::Text(self.file.as_bytes().to_vec());
        let line = super::boxed(Type::Int, mir::Expression::Int(i64::from(self.line_of(each.expression))));
        // Only the first step can warn, and it names the line of the `foreach`.
        let next = |from: mir::Expression| {
            let from = super::boxed(Type::Int, from);
            let passed = vec![mir::Expression::Local(held), from, file.clone(), line.clone()];
            let found = mir::Expression::Runtime("sharp_iteration_next", Type::Mixed, passed);
            mir::Expression::Cast(Type::Int, Box::new(found))
        };
        written.push(mir::Statement::Set(at, next(mir::Expression::Int(0))));
        let before = body.set.clone();
        let (key, value) = match &each.target {
            ForeachTarget::Value(target) => (None, target.value),
            ForeachTarget::KeyValue(target) => (Some(target.key), target.value),
        };
        let mut turn = Vec::new();
        for (target, symbol) in
            key.map(|key| (key, "sharp_iteration_key")).into_iter().chain([(value, "sharp_iteration_value")])
        {
            let Expression::Variable(Variable::Direct(variable)) = target else {
                return self.refuse(target, "A `foreach` into anything but a variable");
            };
            let local = self.store(body, target, variable.name, (Type::Mixed, None))?;
            turn.push(mir::Statement::Set(local, entry(symbol, mir::Expression::Local(at))));
        }
        turn.append(&mut self.statements(body, each.body.statements())?);
        body.set = before;
        let here = Box::new(mir::Expression::Local(at));
        let after =
            mir::Expression::Binary(mir::Binary::Add, Type::Int, here.clone(), Box::new(mir::Expression::Int(1)));
        let none = Box::new(mir::Expression::Int(0));
        let condition = mir::Expression::Binary(mir::Binary::LessOrEqual, Type::Int, none, here);
        let step = vec![mir::Statement::Set(at, next(after))];
        written.push(mir::Statement::Loop { condition, body: turn, step, test_first: true });

        Ok(true)
    }

    /// What a `foreach` of a text runs over, which PHP's warning names by the line of the `foreach`.
    pub(super) fn iterable(
        &mut self,
        body: &mut Body,
        subject: &Expression<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let value = self.value_of(body, subject, Type::Mixed)?;
        let file = mir::Expression::Text(self.file.as_bytes().to_vec());
        let line = super::boxed(Type::Int, mir::Expression::Int(i64::from(self.line_of(subject))));

        Ok(mir::Expression::Runtime("sharp_iterable", Type::Mixed, vec![value, file, line]))
    }

    /// PHP's `(array)` cast.
    pub(super) fn array_cast(&mut self, body: &mut Body, operand: &Expression<'_>) -> Result<Value, Unsupported> {
        let value = self.value_of(body, operand, Type::Mixed)?;

        Ok((self.runtime_array("sharp_to_array", value), Type::Array))
    }

    /// The object and the name of a property that is found while the program runs.
    fn named_property(
        &mut self,
        body: &mut Body,
        access: &PropertyAccess<'_>,
    ) -> Result<Option<[mir::Expression; 2]>, Unsupported> {
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return Ok(None);
        };
        if !self.loose(body, access.object) {
            return Ok(None);
        }
        let object = self.value_of(body, access.object, Type::Mixed)?;

        Ok(Some([object, mir::Expression::Text(name.value.to_vec())]))
    }

    /// The read, with the file and line PHP's warning names where nothing holds the name.
    fn property_read(&self, object: mir::Expression, name: mir::Expression, access: &Access<'_>) -> mir::Expression {
        let file = mir::Expression::Text(self.file.as_bytes().to_vec());
        let line = super::boxed(Type::Int, mir::Expression::Int(i64::from(self.line_of(access))));

        mir::Expression::Runtime("sharp_property", Type::Mixed, vec![object, name, file, line])
    }

    /// What `$object->name` reads from a value of any type.
    pub(super) fn loose_read(&mut self, body: &mut Body, access: &Access<'_>) -> Result<Option<Value>, Unsupported> {
        let Access::Property(property) = access else {
            return Ok(None);
        };
        let held = self.named_property(body, property)?;

        Ok(held.map(|[object, name]| (self.property_read(object, name, access), Type::Mixed)))
    }

    /// Runs a write to the property of a value of any type: `=` where there is no operator, else the operator over what
    /// the property holds and the value, or 1 where `++` and `--` write none.
    pub(super) fn loose_write(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
        operator: Option<Option<mir::Binary>>,
        value: Option<&Expression<'_>>,
    ) -> Result<Option<mir::Statement>, Unsupported> {
        let Expression::Access(held @ Access::Property(access)) = target else {
            return Ok(None);
        };
        let Some([object, name]) = self.named_property(body, access)? else {
            return Ok(None);
        };
        let operand = match value {
            Some(value) => self.value(body, value)?,
            None => (mir::Expression::Int(1), Type::Int),
        };
        let written = match operator {
            None => operand,
            Some(operator) => {
                let current = (self.property_read(object.clone(), name.clone(), held), Type::Mixed);
                self.combined(target, operator, current, operand)?
            }
        };
        let passed = vec![object, name, super::boxed(written.1, written.0)];
        self.raises = true;

        Ok(Some(mir::Statement::Evaluate(mir::Expression::Runtime("sharp_property_set", Type::Mixed, passed))))
    }
}
