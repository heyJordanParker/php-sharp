//! A typed property the constructor may leave unset, which holds nothing until its first write, as PHP's does. An
//! object or a `string` property says so itself: it is a null pointer. An `int`, `float`, `bool` or `array` property
//! has no such word, so it is held as a value of any type, whose null is nothing.

use std::rc::Rc;

use mago_syntax::cst::Access;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;

use super::Body;
use super::CONSTRUCTOR;
use super::Field;
use super::Front;
use super::boxed;
use super::hands_out_this;
use super::is_this;
use super::scope;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

/// The class of the runtime whose `of` throws what PHP does for a read of an unset property.
const THROWER: &[u8] = b"SharpUninitialized";

/// The methods `unserialize` runs on an object before it is whole.
const RESTORERS: [&[u8]; 2] = [b"__unserialize", b"__wakeup"];

/// The name of the property the expression reads of `$this`.
fn of_this<'node>(expression: &'node Expression<'node>) -> Option<&'node [u8]> {
    let Expression::Access(Access::Property(access)) = expression else {
        return None;
    };
    let ClassLikeMemberSelector::Identifier(name) = &access.property else {
        return None;
    };

    is_this(access.object).then_some(name.value)
}

/// Whether the selector names the constructor.
fn calls_constructor(method: &ClassLikeMemberSelector<'_>) -> bool {
    matches!(method, ClassLikeMemberSelector::Identifier(name) if name.value.eq_ignore_ascii_case(CONSTRUCTOR))
}

impl<'program> Front<'program> {
    /// Whether the property may hold nothing: it has no default, null is no value of its type, and its class's
    /// constructor writes it in no statement of its own, or hands `$this` to other code before it does, which may read
    /// the property.
    pub(super) fn may_be_unset(&self, field: &Field<'_>) -> bool {
        // No property has an empty name: such a field is the compiler's own, which it sets itself.
        // A property with no type starts as null.
        if field.name.is_empty() || field.default.is_some() || field.written.is_empty() {
            return false;
        }
        let Some(class) = self.class_named(field.declared_by) else {
            return false;
        };

        self.left_unset_by(class, CONSTRUCTOR, field) || self.restored_without(class, field)
    }

    /// Whether `__unserialize` or `__wakeup` of the class that declares the property, or of one below it, may leave it
    /// unset: `unserialize` runs them on an object no constructor ran on.
    fn restored_without(&self, declaring: usize, field: &Field<'_>) -> bool {
        self.below(declaring).into_iter().any(|class| {
            RESTORERS
                .iter()
                .any(|name| self.find_method(class, name).is_some() && self.left_unset_by(class, name, field))
        })
    }

    /// Whether the class's method of the name writes the property in no statement of its own, or hands `$this` to other
    /// code before it does. A class with no constructor leaves every property unset.
    fn left_unset_by(&self, class: usize, name: &[u8], field: &Field<'_>) -> bool {
        let Some(method) = self.find_method(class, name) else {
            return true;
        };
        let promoted = |parameter: &&mago_syntax::cst::FunctionLikeParameter<'_>| {
            parameter.modifiers.iter().next().is_some() && parameter.variable.name.get(1..) == Some(field.name)
        };
        if method.parameter_list.parameters.iter().any(|parameter| promoted(&parameter)) {
            return false;
        }
        let MethodBody::Concrete(block) = &method.body else {
            return true;
        };

        // A parent's constructor may call a method written below it, which reads the property.
        let parent = self.parent_of(class).ok().flatten().and_then(|parent| self.method_of(parent, CONSTRUCTOR));
        let parent_reads =
            parent.is_some_and(|(held, parent)| self.may_reach_below(held, class, parent, &mut Vec::new()));
        for statement in block.statements.iter() {
            if let Statement::Expression(written) = statement
                && let Expression::Assignment(assignment) = written.expression
                && of_this(assignment.lhs) == Some(field.name)
            {
                return hands_out_this(Node::Expression(assignment.rhs));
            }
            // A call of the parent's class is judged where it is called: most constructors keep `$this` to themselves.
            let above = matches!(statement, Statement::Expression(called)
            if matches!(called.expression, Expression::Call(Call::StaticMethod(call))
                if matches!(call.class, Expression::Parent(_))
                    && !(parent_reads && calls_constructor(&call.method))
                    && !call.argument_list.arguments.iter().any(|argument| {
                        hands_out_this(Node::Expression(argument.value()))
                    })));
            if !above && hands_out_this(Node::Statement(statement)) {
                return true;
            }
        }

        true
    }

    /// Whether the method the class `held` has may run code written below it, on an object of the class `below`: a
    /// method there may then read a property nothing has written. A method that only reads and writes properties, and
    /// calls methods no class below replaces, never does.
    pub(super) fn may_reach_below(
        &self,
        held: usize,
        below: usize,
        method: &Method<'_>,
        walked: &mut Vec<Vec<u8>>,
    ) -> bool {
        scope::runs_text(Node::Method(method)) || self.node_reaches_below(held, below, Node::Method(method), walked)
    }

    fn node_reaches_below(&self, held: usize, below: usize, node: Node<'_, '_>, walked: &mut Vec<Vec<u8>>) -> bool {
        let this = |object: &Expression<'_>| is_this(object);
        let called = match node {
            Node::MethodCall(call) if this(call.object) => match &call.method {
                ClassLikeMemberSelector::Identifier(name) => Some((name.value, &call.argument_list)),
                _ => return true,
            },
            Node::StaticMethodCall(call) => match (call.class, &call.method) {
                (Expression::Parent(_), ClassLikeMemberSelector::Identifier(name)) => {
                    Some((name.value, &call.argument_list))
                }
                _ => return true,
            },
            Node::PropertyAccess(access)
                if this(access.object) && matches!(access.property, ClassLikeMemberSelector::Identifier(_)) =>
            {
                return false;
            }
            Node::DirectVariable(variable) => return variable.name == b"$this",
            _ => None,
        };
        let Some((name, arguments)) = called else {
            let mut reaches = false;
            node.visit_children(&mut |child| reaches |= self.node_reaches_below(held, below, child, walked));

            return reaches;
        };
        if arguments.arguments.iter().any(|argument| {
            self.node_reaches_below(held, below, Node::Expression(argument.value()), walked)
        }) {
            return true;
        }
        // A `parent::` call runs the method above the one that writes it, which no class below replaces.
        let above = matches!(node, Node::StaticMethodCall(_));
        let from = if above { self.parent_of(held).ok().flatten() } else { Some(held) };
        let Some((found, method)) = from.and_then(|from| self.method_of(from, name)) else {
            return true;
        };
        let replaced = !above
            && self.below(held).into_iter().any(|class| {
                class != held
                    && self.find_method(class, name).is_some()
                    && (self.closure(below).contains(&class) || self.closure(class).contains(&below))
            });
        if replaced {
            return true;
        }
        let place = [self.classes[found].full, b"::", name].concat().to_ascii_lowercase();
        if walked.contains(&place) {
            return false;
        }
        walked.push(place);

        self.may_reach_below(found, below, method, walked)
    }

    /// Whether such a property is held as a value of any type.
    pub(super) fn boxed_unset(&self, field: &Field<'_>) -> bool {
        !matches!(field.kind.0, Type::Text | Type::Object) && self.may_be_unset(field)
    }

    /// Whether the property's place holds [`unwritten`] until its first write. A compiled object's place of a text or
    /// an object holds no pointer instead.
    pub(super) fn holds_unwritten(&self, field: &Field<'_>) -> bool {
        self.may_be_unset(field) && (self.script || self.storage(field) == Type::Mixed)
    }

    /// The type of the property's place in an object.
    pub(super) fn storage(&self, field: &Field<'_>) -> Type {
        if self.boxed_unset(field) { Type::Mixed } else { field.kind.0 }
    }

    /// The value of the property's type as its place holds it.
    pub(super) fn stored(&self, field: &Field<'_>, value: mir::Expression) -> mir::Expression {
        if self.boxed_unset(field) { boxed(field.kind.0, value) } else { value }
    }

    /// What a read of each property that is a null pointer while unset throws, by its place.
    pub(super) fn unset_places(&self, fields: &[Rc<Field<'program>>]) -> Vec<mir::Unset> {
        let held = |field: &Field<'_>| self.may_be_unset(field) && !self.boxed_unset(field);
        let unset = fields.iter().enumerate().filter(|(_, field)| held(field));
        unset
            .map(|(index, field)| {
                let name = String::from_utf8_lossy(&named(field)).into_owned();

                let message = format!("Typed property {name} must not be accessed before initialization");

                mir::Unset {
                    field: index,
                    flag: None,
                    exception: mir::Exception::InvalidOperation,
                    message,
                    by_reference: None,
                }
            })
            .collect()
    }

    /// The value of the property, which throws PHP's `Error` where nothing was written to it.
    pub(super) fn field_read(
        &mut self,
        body: &mut Body,
        object: mir::Expression,
        class: mir::ClassId,
        index: usize,
        field: &Field<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let read = |object| mir::Expression::Field(Box::new(object), class, index);
        if !self.may_be_unset(field) {
            return Ok(read(object));
        }
        let Some(thrower) = self.class_named(THROWER) else {
            return Err(self.unsupported("A read of a property that may be unset"));
        };
        let held = body.temporary((Type::Object, Some(self.used[class.0].declared)));
        let local = mir::Expression::Local(held);
        let thrown = vec![mir::Expression::Text(named(field))];
        let of: &[u8] = if self.used[class.0].statics.is_some() { b"ofStatic" } else { b"of" };
        let thrown = mir::Expression::Call(self.function_of(thrower, of), thrown);
        let thrown = vec![mir::Statement::Evaluate(thrown)];
        let (check, value) = if field.kind.0 == Type::Mixed {
            let written = mir::Expression::Runtime("sharp_is_written", Type::Bool, vec![read(local.clone())]);
            let check = mir::Statement::If { condition: written, then: Vec::new(), otherwise: thrown };

            (check, read(local))
        } else if self.boxed_unset(field) && !self.script {
            let empty = mir::Expression::IsNull(Box::new(read(local.clone())));
            let check = mir::Statement::If { condition: empty, then: thrown, otherwise: Vec::new() };

            (check, mir::Expression::Cast(field.kind.0, Box::new(read(local))))
        } else {
            let written = mir::Expression::IsWritten(Box::new(local.clone()), class, index);
            let check = mir::Statement::If { condition: written, then: Vec::new(), otherwise: thrown };
            let value = read(local);
            // A text holds a number or an array of such a property as a value of any type.
            let value =
                if self.boxed_unset(field) { mir::Expression::Cast(field.kind.0, Box::new(value)) } else { value };

            (check, value)
        };
        let before = vec![mir::Statement::Set(held, object), check];

        Ok(mir::Expression::Around(before, Box::new(value), Vec::new()))
    }

    /// The value of a property as `isset` and `??` ask for it, which is null before the first write.
    pub(super) fn field_quiet(&mut self, body: &mut Body, access: &Access<'_>) -> Result<mir::Expression, Unsupported> {
        let (object, class, index, field) = self.property(body, access)?;
        let read = |object| mir::Expression::Field(Box::new(object), class, index);
        if !self.may_be_unset(&field) {
            return Ok(boxed(field.kind.0, read(object)));
        }
        if field.kind.0 == Type::Mixed || self.boxed_unset(&field) {
            return Ok(read(object));
        }
        let held = body.temporary((Type::Object, Some(self.used[class.0].declared)));
        let found = body.temporary((Type::Mixed, None));
        let local = mir::Expression::Local(held);
        let written = mir::Expression::IsWritten(Box::new(local.clone()), class, index);
        let taken = vec![mir::Statement::Set(found, boxed(field.kind.0, read(local)))];
        let before = vec![
            mir::Statement::Set(held, object),
            mir::Statement::Set(found, mir::Expression::Null(Type::Mixed)),
            mir::Statement::If { condition: written, then: taken, otherwise: Vec::new() },
        ];

        Ok(mir::Expression::Around(before, Box::new(mir::Expression::Local(found)), Vec::new()))
    }

    /// `unset($this->name)` of such a property, which holds nothing after it.
    pub(super) fn field_unset(
        &mut self,
        body: &Body,
        value: &Expression<'_>,
    ) -> Result<Option<mir::Statement>, Unsupported> {
        let Some(name) = of_this(value) else {
            return Ok(None);
        };
        if !body.names.contains_key(b"$this".as_slice()) {
            return Ok(None);
        }
        let id = self.use_class(self.class)?;
        let found = self.property_at(id, name);
        let Some(index) = found.filter(|index| self.may_be_unset(&self.used[id.0].properties[*index])) else {
            return Ok(None);
        };
        let field = &self.used[id.0].properties[index];
        let nothing =
            if self.holds_unwritten(field) { unwritten() } else { mir::Expression::Null(self.storage(field)) };
        let this = Box::new(mir::Expression::Local(body.this()));
        let unset = mir::Expression::SetField(this, id, index, Box::new(nothing));

        Ok(Some(mir::Statement::Evaluate(unset)))
    }
}

/// What a property of any type holds until its first write, which a read of it tells from a written null.
pub(super) fn unwritten() -> mir::Expression {
    mir::Expression::Runtime("sharp_unwritten", Type::Mixed, Vec::new())
}

/// The property as PHP's messages write it, `Class::$name`.
fn named(field: &Field<'_>) -> Vec<u8> {
    [field.declared_by, b"::$", field.name].concat()
}
