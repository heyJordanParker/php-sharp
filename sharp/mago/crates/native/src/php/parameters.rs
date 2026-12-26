//! Parameters that take more than one argument.

use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::Kind;
use super::Unsupported;
use super::assign;
use super::boxed;
use super::reference;
use crate::mir;
use crate::mir::Type;

impl Front<'_> {
    /// What the function holds the parameter as: an array of the arguments left over, for a variadic one.
    pub(super) fn parameter_kind(&self, parameter: &FunctionLikeParameter<'_>) -> Result<Kind, Unsupported> {
        if parameter.ampersand.is_some() {
            if parameter.ellipsis.is_some() || parameter.modifiers.iter().next().is_some() {
                return self.refuse(parameter, "A variadic or a promoted parameter by reference");
            }
            // The function takes the shared value the caller's variable is passed in.
            return Ok((Type::Object, None));
        }
        let kind = self.kind(parameter, parameter.hint.as_ref())?;
        // A text's functions are called by name too, which gathers nothing.
        if parameter.ellipsis.is_some() && self.script {
            return self.refuse(parameter, "A variadic parameter of a text");
        }

        Ok(if parameter.ellipsis.is_some() { (Type::Array, None) } else { kind })
    }

    /// The check the function runs on what the parameter holds. A variadic one's arguments are checked as they are
    /// passed.
    pub(super) fn parameter_check(&self, parameter: &FunctionLikeParameter<'_>) -> Option<u64> {
        let checked_by_the_call = parameter.ellipsis.is_some() || parameter.ampersand.is_some();

        if checked_by_the_call { None } else { self.check_of(parameter.hint.as_ref()) }
    }

    /// Holds a parameter by reference as the shared value its local takes.
    pub(super) fn referenced_parameter(body: &mut Body, parameter: &FunctionLikeParameter<'_>, local: mir::Local) {
        if parameter.ampersand.is_some() {
            let name = parameter.variable.name.to_vec();
            body.names.remove(&name);
            body.shared.insert(name, local);
        }
    }

    /// The shared value a parameter by reference takes: the variable's own, or one that the variable is written back
    /// from when the call ends.
    pub(super) fn referenced_argument(
        &mut self,
        body: &mut Body,
        parameter: &FunctionLikeParameter<'_>,
        argument: &Expression<'_>,
        told: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        let Expression::Variable(Variable::Direct(variable)) = argument else {
            return self.referenced_part(body, parameter, argument, told);
        };
        if let Some(&holder) = body.shared.get(variable.name) {
            body.set.insert(variable.name.to_vec());
            return Ok(mir::Expression::Local(holder));
        }
        // A text's function checks what it takes itself.
        let element = if self.script { (Type::Mixed, None) } else { self.kind(parameter, parameter.hint.as_ref())? };
        let set = self.dynamic() || body.set.contains(variable.name);
        let (value, local) = match body.names.get(variable.name).copied().filter(|_| set) {
            Some(local) => {
                if body.locals[local.0] != Type::Mixed && body.locals[local.0] != element.0 {
                    self.widened.insert(variable.name.to_vec());
                    return self.refuse(argument, assign::CHANGES);
                }
                (boxed(element.0, self.value_as(body, argument, element, told)?), local)
            }
            None => {
                let local = self.store(body, argument, variable.name, (Type::Mixed, None))?;
                (mir::Expression::Null(Type::Mixed), local)
            }
        };
        let holder = body.temporary((Type::Object, None));
        let left = mir::Expression::Runtime("sharp_shared_get", Type::Mixed, vec![mir::Expression::Local(holder)]);
        let left = match body.locals[local.0] {
            Type::Mixed => left,
            Type::Object => mir::Expression::Unboxed(Type::Object, Box::new(left)),
            kind => mir::Expression::Cast(kind, Box::new(left)),
        };
        body.back.push(mir::Statement::Set(local, left));
        body.set.insert(variable.name.to_vec());
        let made = mir::Expression::Runtime("sharp_shared_new", Type::Object, vec![value]);

        Ok(mir::Expression::Assign(holder, Box::new(made)))
    }

    /// An entry or a property passed by reference, which the call's shared value starts as and is written back to.
    fn referenced_part(
        &mut self,
        body: &mut Body,
        parameter: &FunctionLikeParameter<'_>,
        argument: &Expression<'_>,
        told: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        // The place is read and then written, so nothing that names it may run code.
        let value = match steady(argument) {
            true if self.script => self.look(body, argument)?,
            true => self.quiet_read(body, argument)?,
            false => None,
        };
        let Some(mut value) = value else {
            return self.refuse(argument, "A value passed by reference that is not a variable");
        };
        if let Some(mask) = self.check_of(parameter.hint.as_ref()) {
            value = self.check(mask, value, told);
            if let mir::Expression::Checked(.., classes) = &mut value {
                *classes = self.script_classes(parameter.hint.as_ref())?;
            }
        }
        let holder = body.temporary((Type::Object, None));
        let left = mir::Expression::Runtime("sharp_shared_get", Type::Mixed, vec![mir::Expression::Local(holder)]);
        let mut back = Vec::new();
        match reference::part_of_shared(body, argument) {
            Some(name) => self.with_shared(body, name, false, &mut back, |front, body, back| {
                front.written_to(body, argument, left, back)
            })?,
            None => self.written_to(body, argument, left, &mut back)?,
        }
        body.back.append(&mut back);
        let made = mir::Expression::Runtime("sharp_shared_new", Type::Object, vec![value]);

        Ok(mir::Expression::Assign(holder, Box::new(made)))
    }

    /// The shared value a parameter by reference takes when the call leaves it out, which starts as its default.
    pub(super) fn referenced_default(default: mir::Expression, kind: Type) -> mir::Expression {
        mir::Expression::Runtime("sharp_shared_new", Type::Object, vec![boxed(kind, default)])
    }

    /// The call, then each write of a variable it was passed by reference since `from`.
    pub(super) fn written_back(body: &mut Body, from: usize, call: mir::Expression) -> mir::Expression {
        if body.back.len() == from {
            return call;
        }

        mir::Expression::Around(Vec::new(), Box::new(call), body.back.split_off(from))
    }

    /// The array a call spreads into a variadic parameter, each of its values checked against the parameter's type.
    fn spread(
        &mut self,
        body: &mut Body,
        parameter: &FunctionLikeParameter<'_>,
        source: &Expression<'_>,
        told: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        let source = self.value_of(body, source, Type::Mixed)?;
        let Some(mask) = self.check_of(parameter.hint.as_ref()) else {
            return Ok(source);
        };
        let array = body.temporary((Type::Array, None));
        let checked = body.temporary((Type::Array, None));
        let key = body.temporary((Type::Mixed, None));
        let value = body.temporary((Type::Mixed, None));
        let mut check = self.check(mask, mir::Expression::Local(value), told);
        if let mir::Expression::Checked(.., classes) = &mut check {
            *classes = self.script_classes(parameter.hint.as_ref())?;
        }
        let kept = mir::Statement::ArraySet(mir::Place::Local(checked), mir::Expression::Local(key), check);
        let walk = vec![
            mir::Statement::Set(array, mir::Expression::Cast(Type::Array, Box::new(source))),
            mir::Statement::Set(checked, mir::Expression::ArrayOf(Vec::new())),
            mir::Statement::ForEach { array, site: None, key: Some(key), value, body: vec![kept] },
        ];
        let left = boxed(Type::Array, mir::Expression::Local(checked));

        Ok(mir::Expression::Around(walk, Box::new(left), Vec::new()))
    }

    /// The expression a call gives each of the parameters, in their order, or none where it leaves one to its default.
    /// An argument written out of order is taken only where its value is what it was at any other moment of the call.
    pub(super) fn placed<'argument>(
        &self,
        node: &Expression<'_>,
        parameters: Option<&FunctionLikeParameterList<'_>>,
        count: usize,
        arguments: &'argument [Argument<'argument>],
    ) -> Result<Vec<Option<&'argument Expression<'argument>>>, Unsupported> {
        let mut placed = vec![None; count];
        let mut last = 0;
        let mut ordered = true;
        for (written, argument) in arguments.iter().enumerate() {
            let (position, value) = match argument {
                Argument::Positional(one) if one.ellipsis.is_none() => (written, one.value),
                Argument::Named(one) => {
                    let named = parameters.and_then(|list| {
                        let is_it = |parameter: &FunctionLikeParameter<'_>| {
                            parameter.variable.name.strip_prefix(b"$") == Some(one.name.value)
                        };
                        list.parameters.iter().position(is_it)
                    });
                    let Some(position) = named else {
                        return self.refuse(argument, "A named argument of no parameter");
                    };
                    (position, one.value)
                }
                Argument::Positional(_) => return self.refuse(argument, "A spread argument of no variadic parameter"),
            };
            let Some(place) = placed.get_mut(position) else {
                return self.refuse(node, "A call with more arguments than parameters");
            };
            ordered &= position >= last;
            last = position;
            *place = Some(value);
        }
        let steady = |value: Option<&Expression<'_>>| {
            value.is_none_or(|value| matches!(value, Expression::Literal(_) | Expression::Variable(_)))
        };
        if !ordered && !placed.iter().all(|value| steady(*value)) {
            return self.refuse(node, "A named argument out of order whose value runs code");
        }

        Ok(placed)
    }

    /// The array a variadic parameter takes: each argument left over as the parameter's type, and each array the call
    /// spreads where the parameter declares none. `told` is what a `TypeError` says of the argument at a place.
    pub(super) fn variadic(
        &mut self,
        body: &mut Body,
        parameter: &FunctionLikeParameter<'_>,
        arguments: &[Argument<'_>],
        told: impl Fn(usize) -> Vec<u8>,
    ) -> Result<mir::Expression, Unsupported> {
        let element = self.kind(parameter, parameter.hint.as_ref())?;
        let mut items = Vec::with_capacity(arguments.len());
        for (position, argument) in arguments.iter().enumerate() {
            items.push(match argument {
                Argument::Positional(one) if one.ellipsis.is_none() => {
                    let value = self.value_as(body, one.value, element, &told(position))?;
                    mir::Item::Next(boxed(element.0, value))
                }
                Argument::Positional(one) => {
                    mir::Item::Spread(self.spread(body, parameter, one.value, &told(position))?)
                }
                Argument::Named(_) => return self.refuse(argument, "A named argument of a variadic parameter"),
            });
        }

        Ok(mir::Expression::ArrayOf(items))
    }
}

/// Whether naming the place runs no code, whenever it is named.
fn steady(place: &Expression<'_>) -> bool {
    match place {
        Expression::Variable(Variable::Direct(_)) | Expression::Literal(_) => true,
        Expression::ArrayAccess(access) => steady(access.array) && steady(access.index),
        Expression::Access(Access::Property(access)) => steady(access.object),
        _ => false,
    }
}
