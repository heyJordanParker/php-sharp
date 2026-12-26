//! Parameters that take more than one argument.

use mago_syntax::cst::Argument;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameter;

use super::Body;
use super::Front;
use super::Kind;
use super::Unsupported;
use super::boxed;
use crate::mir;
use crate::mir::Type;

impl Front<'_> {
    /// What the function holds the parameter as: an array of the arguments left over, for a variadic one.
    pub(super) fn parameter_kind(&mut self, parameter: &FunctionLikeParameter<'_>) -> Result<Kind, Unsupported> {
        if parameter.ampersand.is_some() {
            return self.refuse(parameter, "A parameter by reference");
        }
        let kind = self.kind(parameter, parameter.hint.as_ref())?;

        Ok(if parameter.ellipsis.is_some() { (Type::Array, None) } else { kind })
    }

    /// The check the function runs on what the parameter holds. A variadic one's arguments are checked as they are
    /// passed.
    pub(super) fn parameter_check(&self, parameter: &FunctionLikeParameter<'_>) -> Option<u64> {
        if parameter.ellipsis.is_some() { None } else { self.check_of(parameter.hint.as_ref()) }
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
