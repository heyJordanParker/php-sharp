//! `$this->name[] = $value` and the like, where the property holds a shared value: a local holds the property's array
//! while the write runs, and the shared value is then given what the local holds.

use mago_span::HasSpan;
use mago_syntax::cst::Access;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::Unsupported;
use super::assign::place_of;
use super::loose_part::property_written;
use super::reference::calls;
use crate::mir;
use crate::mir::Type;

impl Front<'_> {
    /// The property under the entry the expression writes, when some `&` binds a property of that name.
    pub(super) fn written_in_celled_part<'held, 'tree>(
        &self,
        expression: &'held Expression<'tree>,
    ) -> Option<&'held Expression<'tree>> {
        property_written(expression).filter(|property| self.bound_root(property))
    }

    /// The property under the entry an `unset` removes, when some `&` binds a property of that name.
    pub(super) fn unset_in_celled_part<'held, 'tree>(
        &self,
        value: &'held Expression<'tree>,
    ) -> Option<&'held Expression<'tree>> {
        let mut held = value;
        while let Expression::ArrayAccess(access) = held {
            held = access.array;
        }
        (self.bound_root(held) && !std::ptr::eq(held, value)).then_some(held)
    }

    /// Whether the expression is a property, or a static property, whose name some `&` binds.
    fn bound_root(&self, expression: &Expression<'_>) -> bool {
        match expression {
            Expression::Access(Access::Property(access)) => {
                matches!(&access.property, ClassLikeMemberSelector::Identifier(name) if self.bound_named(name.value))
            }
            Expression::Access(Access::StaticProperty(access)) => {
                matches!(&access.property, Variable::Direct(name)
                    if self.bound_named(name.name.strip_prefix(b"$").unwrap_or(name.name)))
            }
            _ => false,
        }
    }

    /// A `return` of a write into the array of such a property, which gives the array back before it returns.
    pub(super) fn return_celled_part(
        &mut self,
        body: &mut Body,
        property: &Expression<'_>,
        statement: &Statement<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let calls = calls(Node::Statement(statement));
        let mut returned = None;
        self.with_celled(body, property, Node::Statement(statement), calls, written, |front, body, written| {
            let mut inner = Vec::new();
            front.statement(body, statement, &mut inner)?;
            match (inner.pop(), body.returns) {
                (Some(mir::Statement::Return(Some(value))), Some(kind)) => {
                    let local = body.temporary(kind);
                    inner.push(mir::Statement::Set(local, value));
                    returned = Some(mir::Statement::Return(Some(mir::Expression::Local(local))));
                }
                (Some(other), _) => inner.push(other),
                (None, _) => {}
            }
            written.append(&mut inner);

            Ok(())
        })?;
        written.extend(returned);

        Ok(())
    }

    pub(super) fn write_celled_part(
        &mut self,
        body: &mut Body,
        property: &Expression<'_>,
        expression: &Expression<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let calls = calls(Node::Expression(expression));
        self.with_celled(body, property, Node::Expression(expression), calls, written, |front, body, written| {
            written.push(front.written_effect(body, expression)?);

            Ok(())
        })
    }

    /// Runs `write` while a local holds the array of the property's shared value, which is set back after. Every
    /// read and write of the property inside `within` goes through the local. `calls` keeps the value in the shared
    /// value meanwhile, for code a call runs to see.
    pub(super) fn with_celled(
        &mut self,
        body: &mut Body,
        property: &Expression<'_>,
        within: Node<'_, '_>,
        calls: bool,
        written: &mut Vec<mir::Statement>,
        write: impl FnOnce(&mut Self, &mut Body, &mut Vec<mir::Statement>) -> Result<(), Unsupported>,
    ) -> Result<(), Unsupported> {
        let Expression::Access(held) = property else {
            return self.refuse(property, "This access");
        };
        let (object, class, index, field) = self.property(body, held)?;
        if !self.celled(&field) {
            return write(self, body, written);
        }
        if !matches!(field.kind.0, Type::Array | Type::Mixed) || body.unset.contains(&index) {
            return self.refuse(property, "A write into what may not be an array");
        }
        let owner = body.temporary((Type::Object, Some(self.used[class.0].declared)));
        written.push(mir::Statement::Set(owner, object));
        let cell = || mir::Expression::Field(Box::new(mir::Expression::Local(owner)), class, index);
        let shared = |symbol, kind, given| mir::Expression::Runtime(symbol, kind, given);
        let local = body.temporary((Type::Mixed, None));
        let taken = shared("sharp_shared_get", Type::Mixed, vec![cell()]);
        written.push(mir::Statement::Set(local, taken));
        // With the local its only holder the write copies nothing.
        if !calls {
            let given = vec![cell(), mir::Expression::Null(Type::Mixed)];
            written.push(mir::Statement::Evaluate(shared("sharp_shared_set", Type::Bool, given)));
        }
        let mut places = Vec::new();
        reaches(within, held, &mut places);
        places.push(place_of(property));
        for place in &places {
            body.held.insert(*place, (local, Type::Mixed));
        }
        let ran = write(self, body, written);
        for place in &places {
            body.held.remove(place);
        }
        ran?;
        written.push(mir::Statement::Evaluate(shared(
            "sharp_shared_set",
            Type::Bool,
            vec![cell(), mir::Expression::Local(local)],
        )));

        Ok(())
    }
}

/// The place of each access of the same property of `$this`, or of the same static property, inside the node.
fn reaches(node: Node<'_, '_>, held: &Access<'_>, found: &mut Vec<(u32, u32)>) {
    let same = match (node, held) {
        (Node::PropertyAccess(access), Access::Property(wanted)) => {
            matches!((&access.property, &wanted.property), (ClassLikeMemberSelector::Identifier(one), ClassLikeMemberSelector::Identifier(other))
                if one.value == other.value)
                && matches!(access.object, Expression::Variable(Variable::Direct(variable)) if variable.name == b"$this")
        }
        (Node::StaticPropertyAccess(access), Access::StaticProperty(wanted)) => {
            matches!((&access.property, &wanted.property), (Variable::Direct(one), Variable::Direct(other)) if one.name == other.name)
        }
        _ => false,
    };
    if same {
        let span = node.span();
        found.push((span.start.offset, span.end.offset));
    }
    node.visit_children(&mut |child| reaches(child, held, found));
}
