//! `eval`, `include` and `require` in a text, whose code reads and writes the variables of the text that runs it.

use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;

use super::Body;
use super::Front;
use super::scope;
use crate::mir;

/// Gives each variable of statements that run code its local before they are written, since that code may set a
/// variable before the statements first name it.
pub(super) fn declare_assigned(body: &mut Body, statements: &[Statement<'_>]) {
    if !statements.iter().any(|statement| scope::runs_text(Node::Statement(statement))) {
        return;
    }
    let mut variables = Vec::new();
    for statement in statements {
        scope::variables(Node::Statement(statement), &mut variables);
    }
    for name in variables {
        if !body.names.contains_key(&name) {
            let local = body.temporary((mir::Type::Mixed, None));
            body.names.insert(name, local);
        }
    }
}

impl Front<'_> {
    /// What the interpreter runs the code with: what it runs, then each variable by its name and its local.
    pub(super) fn run_from_text(
        &self,
        body: &Body,
        symbol: &'static str,
        mut arguments: Vec<mir::Expression>,
    ) -> mir::Expression {
        let mut held: Vec<_> = body.names.iter().filter(|(name, _)| name.as_slice() != b"$this").collect();
        held.sort_unstable_by_key(|(_, local)| local.0);
        for (name, local) in held {
            let name = name.strip_prefix(b"$").unwrap_or(name);
            arguments.push(mir::Expression::Text(name.to_vec()));
            arguments.push(mir::Expression::Local(*local));
        }

        mir::Expression::Given(symbol, mir::Type::Mixed, arguments)
    }
}
