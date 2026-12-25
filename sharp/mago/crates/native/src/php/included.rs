//! `eval`, `include` and `require` in a text, whose code reads and writes the variables of the text that runs it.

use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;
use mago_syntax::cst::Static;
use mago_syntax::cst::StaticItem;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::boxed;
use super::scope;
use crate::front::Unsupported;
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

/// Gives each variable that `$one = &$other`, `$one = &$array[$key]`, `$array[$key] = &$other` or `static` names a value
/// its holders hold together, in a local of its own. No plain local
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
    if let Node::Static(declared) = node {
        names.extend(declared.items.iter().map(|item| item.variable().name));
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
    /// `static $name = value`: the variable holds the one value of this declaration, which the first call here makes.
    pub(super) fn declare_static(
        &mut self,
        body: &mut Body,
        declared: &Static<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        for item in declared.items.iter() {
            let variable = item.variable();
            let Some(&holder) = body.shared.get(variable.name).filter(|_| !body.named.is_empty()) else {
                return self.refuse(declared, "A `static` variable here");
            };
            let class = self.classes.get(self.text).map_or(b"".as_slice(), |class| class.name);
            let offset = variable.span.start.offset.to_string();
            let key = [self.file.as_bytes(), class, &body.named, offset.as_bytes()].join(&0);
            let key = super::boxed(mir::Type::Text, mir::Expression::Text(key));

            let found = mir::Expression::Runtime("sharp_static_found", mir::Type::Object, vec![key.clone()]);
            written.push(mir::Statement::Set(holder, found));
            let value = match item {
                StaticItem::Concrete(item) => self.value_of(body, item.value, mir::Type::Mixed)?,
                StaticItem::Abstract(_) => mir::Expression::Null(mir::Type::Mixed),
            };
            let made = mir::Expression::Runtime("sharp_shared_new", mir::Type::Object, vec![value]);
            let held = vec![key, mir::Expression::Local(holder)];
            let kept = mir::Expression::Runtime("sharp_static_keep", mir::Type::Bool, held);
            written.push(mir::Statement::If {
                condition: mir::Expression::IsNull(Box::new(mir::Expression::Local(holder))),
                then: vec![mir::Statement::Set(holder, made), mir::Statement::Evaluate(kept)],
                otherwise: Vec::new(),
            });
            body.set.insert(variable.name.to_vec());
        }

        Ok(())
    }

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
