//! Spec section 2: the parameters a PHP# constructor keeps in a field, which decide whether a borrowed `Disposable`
//! given to it lives as long as the object.

use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_names::binding::MethodParts;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Argument;
use mago_syntax::cst::Assignment;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Instantiation;
use mago_syntax::cst::MethodBody;
use mago_syntax::walker::MutWalker;
use mago_word::word;

use crate::metadata::function_like::KeptParameter;
use crate::scanner::Context;
use crate::this_field::this_field;

/// Each parameter of the constructor `method` the object keeps: a promoted one, one a `this.field = parameter` stores,
/// and one given to a `new` whose object a field of `this` stores.
pub(crate) fn kept_parameters(method: &MethodParts<'_, '_>, context: &Context<'_, '_>) -> Vec<KeptParameter> {
    if method.name != b"__construct" {
        return Vec::new();
    }

    let parameters: Vec<Span> =
        method.parameter_list.parameters.iter().map(|parameter| parameter.variable.span).collect();
    let mut kept: Vec<KeptParameter> = method
        .parameter_list
        .parameters
        .iter()
        .enumerate()
        .filter(|(_, parameter)| parameter.is_promoted_property())
        .map(|(index, _)| KeptParameter { parameter: index as u16, handed_to: None })
        .collect();

    if let MethodBody::Concrete(block) = method.body {
        let mut found = Stored { names: context.resolved_names, parameters: &parameters, kept: &mut kept };
        found.walk_block(block, &mut ());
    }

    kept
}

struct Stored<'walk, 'names, 'arena> {
    names: &'names ResolvedNames<'arena>,
    parameters: &'walk [Span],
    kept: &'walk mut Vec<KeptParameter>,
}

impl Stored<'_, '_, '_> {
    /// The position of the parameter `expression` reads.
    fn parameter(&self, expression: &Expression<'_>) -> Option<u16> {
        let Expression::ConstantAccess(access) = expression.unparenthesized() else {
            return None;
        };
        let Some(Binding::Local(local)) = self.names.binding(&access.name) else {
            return None;
        };

        self.parameters.iter().position(|declaration| *declaration == local.declaration).map(|index| index as u16)
    }

    fn keep(&mut self, kept: KeptParameter) {
        if !self.kept.contains(&kept) {
            self.kept.push(kept);
        }
    }

    /// The parameters `instantiation` takes, which its class's constructor may keep.
    fn hand_over(&mut self, instantiation: &Instantiation<'_>) {
        let Expression::Identifier(class) = instantiation.class else {
            return;
        };
        if !self.names.contains(&class.span().start) {
            return;
        }
        let class = word(self.names.get(class));
        let Some(arguments) = &instantiation.argument_list else {
            return;
        };
        for (position, argument) in arguments.arguments.iter().enumerate() {
            let Argument::Positional(argument) = argument else {
                continue;
            };
            if let Some(parameter) = self.parameter(argument.value) {
                self.keep(KeptParameter { parameter, handed_to: Some((class, position as u16)) });
            }
        }
    }
}

impl<'ast, 'arena> MutWalker<'ast, 'arena, ()> for Stored<'_, '_, 'arena> {
    fn walk_in_assignment(&mut self, assignment: &'ast Assignment<'arena>, _: &mut ()) {
        let stores = matches!(assignment.operator, AssignmentOperator::Assign(_));
        if !stores || this_field(self.names, assignment.lhs).is_none() {
            return;
        }

        if let Some(parameter) = self.parameter(assignment.rhs) {
            self.keep(KeptParameter { parameter, handed_to: None });
        } else if let Expression::Instantiation(instantiation) = assignment.rhs.unparenthesized() {
            self.hand_over(instantiation);
        }
    }
}
