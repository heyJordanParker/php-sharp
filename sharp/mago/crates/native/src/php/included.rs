//! `eval`, `include` and `require` in a text, whose code reads and writes the variables of the text that runs it.

use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::boxed;
use super::scope;
use crate::mir;

/// The name of the local that holds, as an array, the variables a text's code never names, which the code it runs set.
pub const REST: &[u8] = b"{rest}";

/// Gives each variable of statements that run code its local before they are written, since that code may set a
/// variable before the statements first name it, and one local for the variables they never name.
pub(super) fn declare_assigned(body: &mut Body, statements: &[Statement<'_>]) {
    if !statements
        .iter()
        .any(|statement| scope::runs_text(Node::Statement(statement)) || lists_variables(Node::Statement(statement)))
    {
        return;
    }
    let mut variables = Vec::new();
    for statement in statements {
        scope::variables(Node::Statement(statement), &mut variables);
    }
    variables.push(REST.to_vec());
    for name in variables {
        if !body.names.contains_key(&name) {
            let local = body.temporary((mir::Type::Mixed, None));
            body.names.insert(name, local);
        }
    }
}

/// Gives each variable that `$one = &$other`, `$one = &$array[$key]` or `$array[$key] = &$other` names a value it holds
/// together with the others, in a local of its own. No plain local
/// holds such a variable, so every other use of it that reads none is refused.
pub(super) fn declare_shared(body: &mut Body, statements: &[Statement<'_>], written: &mut Vec<mir::Statement>) {
    if statements
        .iter()
        .any(|statement| scope::runs_text(Node::Statement(statement)) || lists_variables(Node::Statement(statement)))
    {
        return;
    }
    let mut names = Vec::new();
    for statement in statements {
        referenced(Node::Statement(statement), &mut names);
    }
    for name in names {
        if body.shared.contains_key(name) {
            continue;
        }
        let held = match body.names.remove(name) {
            Some(parameter) => boxed(body.locals[parameter.0], mir::Expression::Local(parameter)),
            None => mir::Expression::Null(mir::Type::Mixed),
        };
        let holder = body.temporary((mir::Type::Object, None));
        body.shared.insert(name.to_vec(), holder);
        let made = mir::Expression::Runtime("sharp_shared_new", mir::Type::Object, vec![held]);
        written.push(mir::Statement::Set(holder, made));
    }
}

fn referenced<'arena>(node: Node<'_, 'arena>, names: &mut Vec<&'arena [u8]>) {
    if let Node::Assignment(assignment) = node
        && matches!(assignment.operator, AssignmentOperator::Assign(_))
        && let Expression::UnaryPrefix(prefix) = assignment.rhs
        && matches!(prefix.operator, UnaryPrefixOperator::Reference(_))
    {
        match (assignment.lhs, prefix.operand) {
            (Expression::Variable(Variable::Direct(one)), Expression::Variable(Variable::Direct(other))) => {
                names.extend([one.name, other.name]);
            }
            (Expression::Variable(Variable::Direct(one)), Expression::ArrayAccess(_)) => names.push(one.name),
            (Expression::ArrayAccess(_), Expression::Variable(Variable::Direct(other))) => names.push(other.name),
            _ => {}
        }
    }
    node.visit_children(&mut |child| referenced(child, names));
}

fn lists_variables(node: Node<'_, '_>) -> bool {
    let mut found = matches!(node, Node::FunctionCall(call) if matches!(
        call.function,
        Expression::Identifier(name) if name.last_segment().eq_ignore_ascii_case(b"get_defined_vars")
    ));
    node.visit_children(&mut |child| found = found || lists_variables(child));

    found
}

impl Front<'_> {
    /// What the interpreter runs the code with: what it runs, then each variable by its name and its local.
    pub(super) fn run_from_text(
        &self,
        body: &Body,
        symbol: &'static str,
        arguments: Vec<mir::Expression>,
    ) -> mir::Expression {
        self.with_variables(body, symbol, arguments)
    }

    /// PHP's `get_defined_vars` in a text.
    pub(super) fn defined_variables(&self, body: &Body) -> mir::Expression {
        self.with_variables(body, "sharp_variables", Vec::new())
    }

    fn with_variables(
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
