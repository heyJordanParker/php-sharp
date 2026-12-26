//! Variables held by reference. Each names a value it holds together with others, in a local of its own.

use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::Variable;

use super::Body;
use super::boxed;
use super::included::lists_variables;
use super::scope;
use crate::mir;

/// Gives each variable that `$one = &$other`, `$one = &$array[$key]`, `$array[$key] = &$other` or a closure's
/// `use (&$one)` names a shared value. No plain local holds such a variable, so every other use of it that reads none
/// is refused.
pub(super) fn declare_shared(body: &mut Body, statements: &[Statement<'_>], written: &mut Vec<mir::Statement>) {
    for name in shared_names(statements) {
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

/// A shared variable of a text's top-level statements, which the code that runs them holds by name.
pub(super) struct TopLevel {
    pub name: Vec<u8>,
    /// The local the variable starts in, as the code that runs the statements holds it.
    pub initial: mir::Local,
    pub holder: mir::Local,
}

/// As [`declare_shared`], for a text's top-level statements.
pub(super) fn declare_shared_at_top(
    body: &mut Body,
    statements: &[Statement<'_>],
    written: &mut Vec<mir::Statement>,
) -> Vec<TopLevel> {
    let mut started = Vec::new();
    for name in shared_names(statements) {
        let initial = match body.names.get(name) {
            Some(local) => *local,
            None => body.temporary((mir::Type::Mixed, None)),
        };
        body.names.insert(name.to_vec(), initial);
        started.push((name, initial));
    }
    declare_shared(body, statements, written);

    started
        .into_iter()
        .filter_map(|(name, initial)| {
            let holder = *body.shared.get(name)?;
            let name = name.strip_prefix(b"$").unwrap_or(name).to_vec();

            Some(TopLevel { name, initial, holder })
        })
        .collect()
}

/// The names the statements hold by reference, or none where they run text or list their variables, which reads each
/// from a plain local.
fn shared_names<'arena>(statements: &[Statement<'arena>]) -> Vec<&'arena [u8]> {
    let mut names = Vec::new();
    for statement in statements {
        let node = Node::Statement(statement);
        if scope::runs_text(node) || lists_variables(node) {
            return Vec::new();
        }
        referenced(node, &mut names);
    }
    let mut unique = Vec::with_capacity(names.len());
    for name in names {
        if !unique.contains(&name) {
            unique.push(name);
        }
    }

    unique
}

fn referenced<'arena>(node: Node<'_, 'arena>, names: &mut Vec<&'arena [u8]>) {
    if let Node::Closure(closure) = node {
        // The closure's own statements name its own variables.
        let used = closure.use_clause.iter().flat_map(|clause| clause.variables.iter());
        names.extend(used.filter(|one| one.ampersand.is_some()).map(|one| one.variable.name));
        return;
    }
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
