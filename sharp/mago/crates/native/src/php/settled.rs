//! A method a constructor calls on `$this` while some property is unset, which sets each of those it touches before it
//! reads any of them, so the call cannot read a property that holds nothing.

use mago_syntax::cst::Access;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::Unsupported;
use super::scope;

/// How many methods deep a call on `$this` is followed.
const DEPTH: usize = 4;

fn is_this(expression: &Expression<'_>) -> bool {
    matches!(expression, Expression::Variable(Variable::Direct(this)) if this.name == b"$this")
}

/// The name of the property `$this->name` reads or writes, where the node is that.
fn own_property<'program>(node: Node<'program, 'program>) -> Option<&'program [u8]> {
    let Node::PropertyAccess(access) = node else {
        return None;
    };
    match (access.object, &access.property) {
        (object, ClassLikeMemberSelector::Identifier(name)) if is_this(object) => Some(name.value),
        _ => None,
    }
}

/// Whether the code reads or writes the property of `$this`.
fn mentions(node: Node<'_, '_>, name: &[u8]) -> bool {
    let mut found = own_property(node) == Some(name);
    node.visit_children(&mut |child| found = found || mentions(child, name));

    found
}

/// Whether the code says `return $this;`.
fn returns_this(node: Node<'_, '_>) -> bool {
    let mut found = matches!(node, Node::Return(returned) if returned.value.is_some_and(is_this));
    node.visit_children(&mut |child| found = found || returns_this(child));

    found
}

/// Whether other code may get hold of `$this`: it is used as anything but the object of a property's name, of a call
/// of a method it has, or of a `return`.
fn escapes(node: Node<'_, '_>) -> bool {
    match node {
        Node::Return(returned) if returned.value.is_some_and(is_this) => return false,
        Node::PropertyAccess(_) if own_property(node).is_some() => return false,
        Node::MethodCall(call)
            if is_this(call.object) && matches!(call.method, ClassLikeMemberSelector::Identifier(_)) =>
        {
            let mut found = false;
            node.visit_children(&mut |child| {
                let object = matches!(child, Node::Expression(held) if std::ptr::eq(held, call.object));
                found = found || (!object && escapes(child));
            });

            return found;
        }
        _ => {}
    }
    let mut found = match node {
        Node::DirectVariable(variable) => variable.name == b"$this",
        Node::StaticMethodCall(_) => true,
        _ => false,
    };
    node.visit_children(&mut |child| found = found || escapes(child));

    found
}

/// The methods the code calls on `$this`.
fn calls_on_this<'program>(node: Node<'program, 'program>, found: &mut Vec<&'program [u8]>) {
    if let Node::MethodCall(call) = node
        && is_this(call.object)
        && let ClassLikeMemberSelector::Identifier(name) = &call.method
    {
        found.push(name.value);
    }
    node.visit_children(&mut |child| calls_on_this(child, found));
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
        class: usize,
        name: &[u8],
        discarded: bool,
    ) -> Result<Option<Vec<usize>>, Unsupported> {
        let id = self.use_class(self.class)?;
        let unset: Vec<(usize, &[u8])> =
            body.unset.iter().filter_map(|&index| Some((index, self.used[id.0].properties.get(index)?.name))).collect();

        self.settles_named(class, name, &unset, discarded, 0)
    }

    /// The properties of the list that the method of the class and each method below it that declares it again set
    /// before they read any of them, since the object's class picks which runs.
    fn settles_named(
        &mut self,
        class: usize,
        name: &[u8],
        unset: &[(usize, &[u8])],
        discarded: bool,
        depth: usize,
    ) -> Result<Option<Vec<usize>>, Unsupported> {
        let Some((_, method)) = self.method_of(class, name) else {
            return Ok(None);
        };
        let mut methods = vec![method];
        for below in self.below(class) {
            if let Some(again) = self.find_method(below, name)
                && !methods.iter().any(|known| std::ptr::eq(*known, again))
            {
                methods.push(again);
            }
        }
        let mut common: Option<Vec<usize>> = None;
        for method in methods {
            let Some(settled) = self.settles(method, unset, discarded, depth)? else {
                return Ok(None);
            };
            common = Some(match common {
                None => settled,
                Some(held) => held.into_iter().filter(|index| settled.contains(index)).collect(),
            });
        }

        Ok(common)
    }

    /// The properties of the list that the method sets before it reads any of them, none where it could read one.
    fn settles(
        &mut self,
        method: &Method<'_>,
        unset: &[(usize, &[u8])],
        discarded: bool,
        depth: usize,
    ) -> Result<Option<Vec<usize>>, Unsupported> {
        let MethodBody::Concrete(block) = &method.body else {
            return Ok(None);
        };
        if depth > DEPTH || scope::runs_text(Node::Method(method)) || method.modifiers.iter().any(Modifier::is_static) {
            return Ok(None);
        }
        let mut settled: Vec<usize> = Vec::new();
        for statement in block.statements.iter() {
            let left: Vec<(usize, &[u8])> =
                unset.iter().filter(|(index, _)| !settled.contains(index)).copied().collect();
            // Once each property is set, nothing the rest of the method does can read one that holds nothing.
            if left.is_empty() {
                break;
            }
            let node = Node::Statement(statement);
            if escapes(node) || (returns_this(node) && !discarded) {
                return Ok(None);
            }
            let mut calls = Vec::new();
            calls_on_this(node, &mut calls);
            for name in calls {
                if self.settles_named(self.class, name, &left, false, depth + 1)?.is_none() {
                    return Ok(None);
                }
            }
            for &(index, name) in &left {
                if !mentions(node, name) {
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
