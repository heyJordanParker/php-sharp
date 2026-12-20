use mago_names::binding::Binding;
use mago_names::binding::MethodParts;
use mago_span::Span;
use mago_syntax::cst::Argument;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;

use crate::scanner::Context;

const TEST: &[u8] = b"Sharp\\Testing\\Test";
const EXPECT: &[u8] = b"Sharp\\Testing\\Expect";

pub(crate) fn closed_test(method: &MethodParts<'_, '_>, context: &Context<'_, '_>) -> bool {
    let names = context.resolved_names;
    if !context.program.dialect.is_sharp()
        || !method
            .attribute_lists
            .iter()
            .flat_map(|list| list.attributes.iter())
            .any(|attribute| names.get(&attribute.name).eq_ignore_ascii_case(TEST))
    {
        return false;
    }
    let MethodBody::Concrete(block) = method.body else {
        return false;
    };
    let parameters: Vec<Span> =
        method.parameter_list.parameters.iter().map(|parameter| parameter.variable.span).collect();

    !block.statements.is_empty()
        && block.statements.iter().all(|statement| {
            let Statement::Expression(statement) = statement else {
                return false;
            };
            let Expression::Call(Call::Method(call)) = statement.expression.unparenthesized() else {
                return false;
            };
            let [Argument::Positional(condition)] = call.argument_list.arguments.as_slice() else {
                return false;
            };

            names.static_call_class(call).is_some_and(|class| names.get(&class.name).eq_ignore_ascii_case(EXPECT))
                && matches!(&call.method, ClassLikeMemberSelector::Identifier(name) if name.value.eq_ignore_ascii_case(b"that"))
                && Node::Expression(condition.value)
                    .filter_map(|node| match node {
                        Node::ConstantAccess(access) => match names.binding(&access.name) {
                            Some(Binding::Local(local)) if parameters.contains(&local.declaration) => None,
                            Some(Binding::Local(_) | Binding::This | Binding::Member | Binding::Field) => Some(()),
                            _ => None,
                        },
                        _ => None,
                    })
                    .is_empty()
        })
}
