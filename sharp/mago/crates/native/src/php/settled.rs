//! A method a constructor calls on `$this` while some property is unset, which sets each of those it touches before
//! it reads any of them, so the call cannot read a property that holds nothing.

use mago_syntax::cst::Access;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::Unsupported;
use super::hands_out_this;
use super::scope;

/// The name of the property `$this->name` reads or writes, where the node is that.
fn own_property<'program>(node: Node<'program, 'program>) -> Option<&'program [u8]> {
    let Node::PropertyAccess(access) = node else {
        return None;
    };
    match (access.object, &access.property) {
        (Expression::Variable(Variable::Direct(this)), ClassLikeMemberSelector::Identifier(name))
            if this.name == b"$this" =>
        {
            Some(name.value)
        }
        _ => None,
    }
}

/// Whether the code reads or writes the property of `$this`.
fn mentions(node: Node<'_, '_>, name: &[u8]) -> bool {
    let mut found = own_property(node) == Some(name);
    node.visit_children(&mut |child| found = found || mentions(child, name));

    found
}

/// Whether the statement is `return $this;`.
fn returns_this(statement: &Statement<'_>) -> bool {
    matches!(statement, Statement::Return(returned)
        if matches!(returned.value, Some(Expression::Variable(Variable::Direct(this))) if this.name == b"$this"))
}

/// Whether the statement is `$this->name = value;`, where the value never names the property.
fn sets(statement: &Statement<'_>, name: &[u8]) -> bool {
    let Statement::Expression(statement) = statement else {
        return false;
    };
    let Expression::Assignment(assignment) = statement.expression else {
        return false;
    };
    let Expression::Access(Access::Property(access)) = assignment.lhs else {
        return false;
    };

    matches!(assignment.operator, AssignmentOperator::Assign(_))
        && own_property(Node::PropertyAccess(access)) == Some(name)
        && !mentions(Node::Expression(assignment.rhs), name)
}

impl Front<'_> {
    /// The unset properties of the body that the method sets before it reads any of them, which a call of it on `$this`
    /// then leaves set. None where it could read one that holds nothing, or hand `$this` to code that could. A method
    /// that returns `$this` is called for its effect alone, since its result could be read through another name.
    pub(super) fn settled_by(
        &mut self,
        body: &Body,
        method: &Method<'_>,
        discarded: bool,
    ) -> Result<Option<Vec<usize>>, Unsupported> {
        let MethodBody::Concrete(block) = &method.body else {
            return Ok(None);
        };
        if scope::runs_text(Node::Method(method)) {
            return Ok(None);
        }
        let id = self.use_class(self.class)?;
        let unset: Vec<(usize, &[u8])> =
            body.unset.iter().filter_map(|&index| Some((index, self.used[id.0].properties.get(index)?.name))).collect();
        let mut settled = Vec::new();
        for statement in block.statements.iter() {
            if returns_this(statement) {
                if !discarded {
                    return Ok(None);
                }
                continue;
            }
            if hands_out_this(Node::Statement(statement)) {
                return Ok(None);
            }
            for &(index, name) in &unset {
                if settled.contains(&index) || !mentions(Node::Statement(statement), name) {
                    continue;
                }
                if !sets(statement, name) {
                    return Ok(None);
                }
                settled.push(index);
            }
        }

        Ok(Some(settled))
    }
}
