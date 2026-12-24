//! What text a method runs shares with it. `eval` and `include` run in the method's scope: they read and write its
//! variables, and reach `$this` and what its class may use.
//!
//! Such a method holds each variable as a value of any type, and an array of them by name. A call that runs text fills
//! the array, hands it over in a slot, and reads each variable back from the array the text leaves there.

use mago_syntax::cst::Construct;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;

use super::ARRAY;
use super::Body;
use super::Front;
use super::boxed;
use crate::mir;
use crate::mir::Type;

/// The locals a method that runs text holds its scope in.
#[derive(Clone, Copy)]
pub(super) struct Scope {
    /// The array of the variables by name, which keeps what the text alone set from one call to the next.
    held: mir::Local,
    /// Where the array is handed to the text, and the text leaves the next one.
    slot: mir::Local,
}

/// Whether the code holds `eval`, `include` or `require`.
pub(super) fn runs_text(node: Node<'_, '_>) -> bool {
    let mut found = matches!(
        node,
        Node::Construct(
            Construct::Eval(_)
                | Construct::Include(_)
                | Construct::IncludeOnce(_)
                | Construct::Require(_)
                | Construct::RequireOnce(_)
        )
    );
    node.visit_children(&mut |child| found = found || runs_text(child));

    found
}

fn variables(node: Node<'_, '_>, found: &mut Vec<Vec<u8>>) {
    if let Node::DirectVariable(variable) = node
        && variable.name != b"$this"
        && !found.iter().any(|name| name == variable.name)
    {
        found.push(variable.name.to_vec());
    }
    node.visit_children(&mut |child| variables(child, found));
}

/// The key a variable has in the scope's array, which is its name with no `$`.
fn key(name: &[u8]) -> mir::Expression {
    let name = name.strip_prefix(b"$").unwrap_or(name);

    boxed(Type::Text, mir::Expression::Text(name.to_vec()))
}

/// The variables of the scope, in the order of their locals.
fn held_variables(body: &Body) -> Vec<(mir::Local, Vec<u8>)> {
    let named = body.names.iter().filter(|(name, _)| name.as_slice() != b"$this");
    let mut variables: Vec<_> = named.map(|(name, local)| (*local, name.clone())).collect();
    variables.sort_unstable_by_key(|(local, _)| local.0);

    variables
}

impl Front<'_> {
    /// Gives each variable of a method that runs text a local of any type, which the parameters are copied into.
    pub(super) fn scope(&mut self, body: &mut Body, method: Node<'_, '_>, statements: &mut Vec<mir::Statement>) {
        let mut names = Vec::new();
        variables(method, &mut names);
        for name in names {
            let parameter = body.names.get(&name).copied();
            let local = body.temporary((Type::Mixed, None));
            if let Some(parameter) = parameter
                && let Some(kind) = body.locals.get(parameter.0).copied()
            {
                let value = mir::Expression::Local(parameter);
                let value = if kind == Type::Mixed { value } else { boxed(kind, value) };
                statements.push(mir::Statement::Set(local, value));
            }
            body.set.insert(name.clone());
            body.names.insert(name, local);
        }
        let held = body.temporary((Type::Array, None));
        let slot = body.temporary((Type::Mixed, None));
        statements.push(mir::Statement::Set(held, mir::Expression::ArrayOf(Vec::new())));
        body.scope = Some(Scope { held, slot });
    }

    /// A call of the runtime that runs text, with what it runs first, then the scope, `$this` and the class.
    pub(super) fn in_scope(
        &mut self,
        body: &Body,
        symbol: &'static str,
        mut arguments: Vec<mir::Expression>,
    ) -> Option<mir::Expression> {
        let scope = body.scope?;
        let variables = held_variables(body);
        let held = || mir::Expression::Local(scope.held);
        let mut before: Vec<_> = variables
            .iter()
            .map(|(local, name)| {
                let value = mir::Expression::Local(*local);
                mir::Statement::ArraySet(mir::Place::Local(scope.held), key(name), value)
            })
            .collect();
        before.push(mir::Statement::Set(scope.slot, boxed(Type::Array, held())));

        arguments.push(mir::Expression::Address(scope.slot));
        arguments.push(match body.names.get(b"$this".as_slice()) {
            Some(this) => boxed(Type::Object, mir::Expression::Local(*this)),
            None => mir::Expression::Null(Type::Mixed),
        });
        arguments.push(mir::Expression::Text(self.classes[self.class].full.to_vec()));

        let left = mir::Expression::Checked(ARRAY, Box::new(mir::Expression::Local(scope.slot)));
        let mut after = vec![mir::Statement::Set(scope.held, mir::Expression::Cast(Type::Array, Box::new(left)))];
        after.extend(variables.iter().map(|(local, name)| {
            let value = mir::Expression::ArrayGet(Box::new(held()), Box::new(key(name)));
            mir::Statement::Set(*local, value)
        }));
        let call = mir::Expression::Given(symbol, Type::Mixed, arguments);

        Some(mir::Expression::Around(before, Box::new(call), after))
    }
}
