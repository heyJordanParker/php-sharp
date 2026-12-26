//! Parameters that take more than one argument.

use mago_syntax::cst::Argument;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::Kind;
use super::Unsupported;
use super::boxed;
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
            return self.refuse(argument, "A value passed by reference that is not a variable");
        };
        if let Some(&holder) = body.shared.get(variable.name) {
            body.set.insert(variable.name.to_vec());
            return Ok(mir::Expression::Local(holder));
        }
        let element = self.kind(parameter, parameter.hint.as_ref())?;
        let set = self.dynamic() || body.set.contains(variable.name);
        let (value, local) = match body.names.get(variable.name).copied().filter(|_| set) {
            Some(local) => {
                if body.locals[local.0] != Type::Mixed && body.locals[local.0] != element.0 {
                    return self.refuse(argument, "A variable passed by reference to a parameter of another type");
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
                Argument::Positional(one) if parameter.hint.is_none() => {
                    mir::Item::Spread(self.value_of(body, one.value, Type::Mixed)?)
                }
                _ => return self.refuse(argument, "A named or a spread argument"),
            });
        }

        Ok(mir::Expression::ArrayOf(items))
    }
}
