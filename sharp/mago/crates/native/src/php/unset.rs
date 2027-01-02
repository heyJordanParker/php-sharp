//! A typed property the constructor may leave unset, which holds nothing until its first write, as PHP's does. An
//! object or a `string` property says so itself: it is a null pointer. An `int`, `float`, `bool` or `array` property
//! has no such word, so it is held as a value of any type, whose null is nothing.

use std::rc::Rc;

use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_span::HasSpan;
use mago_syntax::cst::Access;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::Node;
use mago_syntax::cst::Property;
use mago_syntax::cst::PropertyItem;
use mago_syntax::cst::Statement;

use super::Body;
use super::CONSTRUCTOR;
use super::Field;
use super::Front;
use super::boxed;
use super::hands_out_this;
use super::is_this;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

/// The writers of a `readonly` property, whose first write is its only one.
pub(super) const ONCE: u8 = 3;

/// The class of the runtime whose `of` throws what PHP does for a read of an unset property.
pub(super) const THROWER: &[u8] = b"SharpUninitialized";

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

/// Adds the name of each property an `unset` of the code names.
pub(super) fn names(node: Node<'_, '_>, found: &mut HashSet<Vec<u8>>) {
    if let Node::Unset(unset) = node {
        for value in unset.values.iter() {
            if let Expression::Access(Access::Property(access)) = value
                && let ClassLikeMemberSelector::Identifier(name) = &access.property
            {
                found.insert(name.value.to_vec());
            }
        }
    }
    node.visit_children(&mut |child| names(child, found));
}

/// Adds the name of each property that code outside a constructor assigns to.
pub(super) fn rewritten(node: Node<'_, '_>, within: bool, found: &mut HashSet<Vec<u8>>) {
    let within = match node {
        Node::Method(method) => !method.name.value.eq_ignore_ascii_case(CONSTRUCTOR),
        _ => within,
    };
    if within
        && let Node::Assignment(assignment) = node
        && let Expression::Access(Access::Property(access)) = assignment.lhs
        && let ClassLikeMemberSelector::Identifier(name) = &access.property
    {
        found.insert(name.value.to_vec());
    }
    node.visit_children(&mut |child| rewritten(child, within, found));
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
        if field.name.is_empty() || self.celled(field) {
            return false;
        }
        // A property with no type starts as null, and holds nothing once an `unset` removes it.
        if field.written.is_empty() {
            return self.removed(field);
        }
        let key = (field.declared_by.as_ptr() as usize, field.name.as_ptr() as usize);
        if let Some(&known) = self.leaves_unset.borrow().get(&key) {
            return known;
        }
        // A class below may declare the property again, which both hold in one place, so what one says holds for both.
        let again = || {
            let class = self.class_named(field.declared_by)?;
            let related = self.below(class).into_iter().chain(self.closure(class)).filter(|&held| held != class);

            related.filter(|_| !field.private).find(|&held| {
                self.declares(held, field.name).is_some_and(|(default, once)| {
                    let writers = if once { ONCE } else { 0 };
                    let declared_by = self.classes[held].full;

                    !default && self.starts_unset(&Field { declared_by, default: None, writers, ..field.clone() })
                })
            })
        };
        let unset = field.default.is_none() && self.starts_unset(field) || again().is_some();
        self.leaves_unset.borrow_mut().insert(key, unset);

        unset
    }

    /// Whether the class itself declares a typed property of the name that a class below shares, and then whether it
    /// has a default, and is `readonly`.
    fn declares(&self, class: usize, name: &[u8]) -> Option<(bool, bool)> {
        let shared = |modifiers: &[Modifier<'_>]| {
            !modifiers.iter().any(|modifier| matches!(modifier, Modifier::Private(_) | Modifier::Static(_)))
        };
        let once = |modifiers: &[Modifier<'_>]| self.writers(class, modifiers) == ONCE;
        let named = |written: &[u8]| written.strip_prefix(b"$") == Some(name);
        self.members_of(class).into_iter().find_map(|(_, member)| match member {
            ClassLikeMember::Property(Property::Plain(property)) => {
                let modifiers = property.modifiers.as_slice();
                let item = property.items.iter().find(|item| named(item.variable().name))?;
                let default = matches!(item, PropertyItem::Concrete(_));

                (property.hint.is_some() && shared(modifiers)).then(|| (default, once(modifiers)))
            }
            ClassLikeMember::Method(method) if method.name.value.eq_ignore_ascii_case(CONSTRUCTOR) => {
                let parameter =
                    method.parameter_list.parameters.iter().find(|parameter| {
                        parameter.modifiers.iter().next().is_some() && named(parameter.variable.name)
                    })?;
                let modifiers = parameter.modifiers.as_slice();

                (parameter.hint.is_some() && shared(modifiers)).then(|| (false, once(modifiers)))
            }
            _ => None,
        })
    }

    /// Whether an object may reach code before its constructor wrote the property, which has a type and no default.
    fn starts_unset(&self, field: &Field<'_>) -> bool {
        if self.makes_bare || (field.writers == ONCE && self.rewritten.contains(field.name)) {
            return true;
        }
        let Some(class) = self.class_named(field.declared_by) else {
            return false;
        };

        // A class below may have a constructor of its own that leaves a property of its parent unset.
        let below = |held: usize| held != class && self.find_method(held, CONSTRUCTOR).is_some();
        let by_a_class_below =
            self.below(class).into_iter().any(|held| below(held) && self.left_unset_by(held, CONSTRUCTOR, field));

        self.left_unset_by(class, CONSTRUCTOR, field) || by_a_class_below || self.restored_without(class, field)
    }

    /// Whether a property with no type is one some `unset` of the program removes, which then holds nothing until its
    /// next write.
    pub(super) fn removed(&self, field: &Field<'_>) -> bool {
        !self.script && field.written.is_empty() && !field.name.is_empty() && self.unsets.contains(field.name)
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

        // A parent's constructor that hands out `$this` may reach a method that reads the property.
        let parent = self.parent_of(class).ok().flatten().and_then(|parent| self.method_of(parent, CONSTRUCTOR));
        let parent_hands_out = parent.is_some_and(|(_, parent)| hands_out_this(Node::Method(parent)));
        // A property of a class above is left to the constructor `parent::__construct` runs, unless this one writes it.
        let inherited = self.classes.get(class).is_some_and(|held| held.full != field.declared_by);
        for statement in block.statements.iter() {
            if let Statement::Expression(written) = statement
                && let Expression::Assignment(assignment) = written.expression
                && of_this(assignment.lhs) == Some(field.name)
            {
                return hands_out_this(Node::Expression(assignment.rhs));
            }
            if inherited
                && let Statement::Expression(called) = statement
                && let Expression::Call(Call::StaticMethod(call)) = called.expression
                && matches!(call.class, Expression::Parent(_))
                && calls_constructor(&call.method)
            {
                // What the parent's constructor writes is written before anything it hands `$this` to runs.
                return parent.is_none_or(|(held, _)| self.left_unset_by(held, CONSTRUCTOR, field));
            }
            // A call of the parent's class is judged where it is called: most constructors keep `$this` to themselves.
            let above = matches!(statement, Statement::Expression(called)
            if matches!(called.expression, Expression::Call(Call::StaticMethod(call))
                if matches!(call.class, Expression::Parent(_))
                    && !(parent_hands_out && calls_constructor(&call.method))
                    && !call.argument_list.arguments.iter().any(|argument| {
                        hands_out_this(Node::Expression(argument.value()))
                    })));
            if !above && hands_out_this(Node::Statement(statement)) {
                return true;
            }
        }

        true
    }

    /// Whether such a property is held as a value of any type.
    pub(super) fn boxed_unset(&self, field: &Field<'_>) -> bool {
        !matches!(field.kind.0, Type::Text | Type::Object) && self.may_be_unset(field)
    }

    /// Whether the property's place holds [`unwritten`] until its first write. A compiled object's place of a text or
    /// an object holds no pointer instead.
    pub(super) fn holds_unwritten(&self, field: &Field<'_>) -> bool {
        self.may_be_unset(field) && !self.removed(field) && (self.script || self.storage(field) == Type::Mixed)
    }

    /// Each property name some `&` binds or a call passes where the function keeps the reference, with the classes
    /// that declare such a property: the classes a binder stands in, and those above them.
    fn cells(&self) -> &HashMap<Vec<u8>, HashSet<Vec<u8>>> {
        self.celled.get_or_init(|| {
            let mut found: HashMap<Vec<u8>, HashSet<Vec<u8>>> = HashMap::default();
            let mut binders: Vec<(Vec<u8>, usize)> = Vec::new();
            for (name, classes) in &self.bound_in {
                binders.extend(classes.iter().filter_map(|class| Some((name.clone(), self.class_named(class)?))));
            }
            if !self.script {
                for class in 0..self.classes.len() {
                    binders.extend(self.kept_properties(class).into_iter().map(|name| (name.to_vec(), class)));
                }
            }
            for (name, binder) in binders {
                // The binder's own property, or one its ancestors declare.
                for above in self.closure(binder) {
                    let classes = found.entry(name.clone()).or_default();
                    classes.insert(self.classes[above].full.to_vec());
                    // A class below that declares it again holds it in the same place.
                    if self.declares(above, &name).is_some() {
                        classes.extend(self.below(above).into_iter().map(|held| self.classes[held].full.to_vec()));
                    }
                }
            }

            found
        })
    }

    /// Whether the property holds a shared value, which `$object->name = &$value` makes some other variable hold too.
    pub(super) fn celled(&self, field: &Field<'_>) -> bool {
        if self.script || field.name.is_empty() {
            return false;
        }

        self.cells().get(field.name).is_some_and(|declared| declared.contains(field.declared_by))
    }

    /// Whether any class binds a property of the name, so a read of the name may reach a shared value.
    pub(super) fn bound_named(&self, name: &[u8]) -> bool {
        !self.script && self.cells().contains_key(name)
    }

    /// The type of the property's place in an object.
    pub(super) fn storage(&self, field: &Field<'_>) -> Type {
        if self.celled(field) {
            Type::Object
        } else if self.boxed_unset(field) {
            Type::Mixed
        } else {
            field.kind.0
        }
    }

    /// The value of the property's type as its place holds it, which a shared value holds for a property of one.
    pub(super) fn stored(&self, field: &Field<'_>, value: mir::Expression) -> mir::Expression {
        if self.celled(field) {
            mir::Expression::Runtime("sharp_shared_new", Type::Object, vec![boxed(field.kind.0, value)])
        } else if self.boxed_unset(field) {
            boxed(field.kind.0, value)
        } else {
            value
        }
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
        (class, index): (mir::ClassId, usize),
        field: &Field<'program>,
        at: &impl HasSpan,
    ) -> Result<mir::Expression, Unsupported> {
        if self.reads_hook(&object, field) {
            return Ok(self.hook_read(object, field));
        }
        let read = |object| mir::Expression::Field(Box::new(object), class, index);
        if self.celled(field) {
            let given = vec![read(object)];
            let value = mir::Expression::Runtime("sharp_shared_get", Type::Mixed, given);

            return Ok(match field.kind.0 {
                Type::Mixed => value,
                kind => mir::Expression::Cast(kind, Box::new(value)),
            });
        }
        if !self.may_be_unset(field) {
            return Ok(read(object));
        }
        if self.removed(field) {
            return Ok(self.removed_read(body, object, (class, index), field, at));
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

    /// Whether something has written the property, which may hold nothing.
    pub(super) fn is_written(
        &self,
        object: mir::Expression,
        (class, index): (mir::ClassId, usize),
        field: &Field<'_>,
    ) -> mir::Expression {
        let read = |object| mir::Expression::Field(Box::new(object), class, index);
        if field.kind.0 == Type::Mixed {
            mir::Expression::Runtime("sharp_is_written", Type::Bool, vec![read(object)])
        } else if self.boxed_unset(field) && !self.script {
            let empty = mir::Expression::IsNull(Box::new(read(object)));

            mir::Expression::Unary(mir::Unary::Not, Box::new(empty))
        } else {
            mir::Expression::IsWritten(Box::new(object), class, index)
        }
    }

    /// The value of a property with no type that an `unset` may have removed, which is null with PHP's warning where
    /// nothing was written to it since.
    fn removed_read(
        &self,
        body: &mut Body,
        object: mir::Expression,
        (class, index): (mir::ClassId, usize),
        field: &Field<'program>,
        at: &impl HasSpan,
    ) -> mir::Expression {
        let held = body.temporary((Type::Object, Some(self.used[class.0].declared)));
        let found = body.temporary((Type::Mixed, None));
        let local = mir::Expression::Local(held);
        let read = mir::Expression::Field(Box::new(local.clone()), class, index);
        let written = mir::Expression::Runtime("sharp_is_written", Type::Bool, vec![read.clone()]);
        let name = mir::Expression::Text(field.name.to_vec());
        let warned = self.property_read(boxed(Type::Object, local), name, at);
        let before = vec![
            mir::Statement::Set(held, object),
            mir::Statement::Set(found, mir::Expression::Null(Type::Mixed)),
            mir::Statement::If {
                condition: written,
                then: vec![mir::Statement::Set(found, read)],
                otherwise: vec![mir::Statement::Evaluate(warned)],
            },
        ];

        mir::Expression::Around(before, Box::new(mir::Expression::Local(found)), Vec::new())
    }

    /// The value of a property as `isset` and `??` ask for it, which is null before the first write.
    pub(super) fn field_quiet(&mut self, body: &mut Body, access: &Access<'_>) -> Result<mir::Expression, Unsupported> {
        let (object, class, index, field) = self.property(body, access)?;
        let read = |object| mir::Expression::Field(Box::new(object), class, index);
        if self.celled(&field) {
            return Ok(mir::Expression::Runtime("sharp_shared_get", Type::Mixed, vec![read(object)]));
        }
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

    /// `unset($object->name)` of properties that hold nothing after it, none where one of the values is anything else.
    pub(super) fn field_unsets(
        &mut self,
        body: &mut Body,
        values: &[&Expression<'_>],
    ) -> Result<Option<Vec<mir::Statement>>, Unsupported> {
        let named = |value: &&Expression<'_>| {
            matches!(value, Expression::Access(Access::Property(access))
                if matches!(access.property, ClassLikeMemberSelector::Identifier(_)))
        };
        if !values.iter().all(named) {
            return Ok(None);
        }
        let mut statements = Vec::new();
        for value in values.iter().copied() {
            let Expression::Access(access) = value else {
                return Ok(None);
            };
            let (object, id, index, field) = self.property(body, access)?;
            if !self.may_be_unset(&field) {
                return Ok(None);
            }
            let nothing = if self.holds_unwritten(&field) || self.removed(&field) {
                unwritten()
            } else {
                mir::Expression::Null(self.storage(&field))
            };
            let unset = mir::Expression::SetField(Box::new(object), id, index, Box::new(nothing));
            statements.push(mir::Statement::Evaluate(unset));
        }

        Ok(Some(statements))
    }
}

/// What a property of any type holds until its first write, which a read of it tells from a written null.
pub(super) fn unwritten() -> mir::Expression {
    mir::Expression::Runtime("sharp_unwritten", Type::Mixed, Vec::new())
}

/// The property as PHP's messages write it, `Class::$name`.
pub(super) fn named(field: &Field<'_>) -> Vec<u8> {
    [super::guarded::shown(field.declared_by), b"::$", field.name].concat()
}
