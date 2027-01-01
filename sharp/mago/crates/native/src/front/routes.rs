//! A call that maps a route, as `routes.get(path, this.items.show)`. A request takes one route of an app's many, so the
//! call first asks the path whether the request is another route's, and only then makes the function of the handler.

use mago_syntax::cst::Argument;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::ROUTES;
use crate::mir;
use crate::mir::Type;

/// The methods of `Routes` that map one path to a handler.
const MAPPED: [&[u8]; 5] = [b"get", b"post", b"put", b"patch", b"delete"];

impl Front<'_, '_> {
    /// `made`, the call the expression makes, or for one that maps a route, that call where the request may be the
    /// route's and the `Routes` itself where it is not.
    pub(super) fn unless_passed(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        made: mir::Expression,
    ) -> mir::Expression {
        let Expression::Call(Call::Method(call)) = expression.unparenthesized() else { return made };
        let ClassLikeMemberSelector::Identifier(name) = &call.method else { return made };
        if !MAPPED.contains(&name.value) || self.class_of(body, call.object).is_none_or(|of| of.class != ROUTES) {
            return made;
        }
        let Some(Argument::Positional(path)) = call.argument_list.arguments.first() else { return made };
        let Some(passed) = self
            .class_of(body, path.value)
            .and_then(|class| self.method_of(body.tables, &class, b"passedBy", Vec::new()))
        else {
            return made;
        };
        let (function, mut values) = match made {
            mir::Expression::Call(function, values) if values.len() > 2 && values[2..].iter().all(is_idle) => {
                (function, values)
            }
            made => return made,
        };
        let (mut before, routes) =
            started(body, std::mem::replace(&mut values[0], mir::Expression::Null(Type::Object)));
        let path = body.temporary(Type::Object);
        before.push(mir::Statement::Set(path, std::mem::replace(&mut values[1], mir::Expression::Local(path))));
        values[0] = mir::Expression::Local(routes);
        let asked = mir::Expression::Call(passed.id, [path, routes].map(mir::Expression::Local).to_vec());
        before.push(mir::Statement::If {
            condition: mir::Expression::Unary(mir::Unary::Not, Box::new(asked)),
            then: vec![mir::Statement::Evaluate(mir::Expression::Call(function, values))],
            otherwise: Vec::new(),
        });

        // Each of these methods gives the `Routes` it is called on.
        mir::Expression::Around(before, Box::new(mir::Expression::Local(routes)), Vec::new())
    }
}

/// What runs before the call on `routes`, and the local that holds it: for one that maps a route before, all that maps
/// it, so a chain of them is statements one after another.
fn started(body: &mut Body<'_>, routes: mir::Expression) -> (Vec<mir::Statement>, mir::Local) {
    let (site, routes) = match routes {
        mir::Expression::At(site, routes) => (Some(site), *routes),
        routes => (None, routes),
    };
    let mapped = match &routes {
        mir::Expression::Around(_, held, _) => match **held {
            mir::Expression::Local(held) => Some(held),
            _ => None,
        },
        _ => None,
    };
    match (mapped, routes) {
        (Some(held), mir::Expression::Around(mut before, ..)) => {
            if let (Some(mir::Statement::If { then, .. }), Some(site)) = (before.last_mut(), site)
                && let Some(mir::Statement::Evaluate(call)) = then.pop()
            {
                then.push(mir::Statement::Evaluate(mir::Expression::At(site, Box::new(call))));
            }

            (before, held)
        }
        (_, routes) => {
            let held = body.temporary(Type::Object);
            let routes = match site {
                Some(site) => mir::Expression::At(site, Box::new(routes)),
                None => routes,
            };

            (vec![mir::Statement::Set(held, routes)], held)
        }
    }
}

/// Whether working the value out does nothing but make it, so no one sees whether it was.
fn is_idle(value: &mir::Expression) -> bool {
    match value {
        mir::Expression::At(_, value) => is_idle(value),
        mir::Expression::Int(_)
        | mir::Expression::Bool(_)
        | mir::Expression::Text(_)
        | mir::Expression::Null(_)
        | mir::Expression::Local(_)
        | mir::Expression::Allocate(_) => true,
        mir::Expression::Table { entries, .. } => {
            entries.iter().all(|(key, value)| is_idle(key) && value.as_ref().is_none_or(is_idle))
        }
        mir::Expression::Field(object, ..) => is_idle(object),
        mir::Expression::Initialize(object, _, fields) => {
            is_idle(object) && fields.iter().all(|(_, value)| is_idle(value))
        }
        _ => false,
    }
}
