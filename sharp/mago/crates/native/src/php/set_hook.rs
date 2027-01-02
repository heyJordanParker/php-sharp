//! A property with a `set` hook, which every write outside that hook calls. Its value is the property's own field, so
//! a read takes it as it takes any other.

use mago_syntax::cst::Access;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::HookedProperty;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::Property;
use mago_syntax::cst::PropertyHook;
use mago_syntax::cst::PropertyHookBody;
use mago_syntax::cst::PropertyHookConcreteBody;
use mago_syntax::cst::PropertyItem;
use mago_syntax::cst::Statement;

use super::Body;
use super::Field;
use super::Front;
use super::UNTOLD;
use super::Unsupported;
use super::boxed;
use super::guarded::shown;
use super::is_this;
use super::unset::ONCE;
use super::unset::named;
use crate::mir;
use crate::mir::Type;

/// What the name of a hook's function starts with, before the property's name. No method's name has a space.
pub(super) const SET_HOOK: &[u8] = b"set hook ";
/// The same for the `get` hook.
pub(super) const GET_HOOK: &[u8] = b"get hook ";

/// The hook of the declaration with that name.
fn hook_named<'program>(
    hooked: &'program HookedProperty<'program>,
    name: &[u8],
) -> Option<&'program PropertyHook<'program>> {
    hooked.hook_list.hooks.iter().find(|hook| hook.name.value.eq_ignore_ascii_case(name))
}

fn item_name<'program>(item: &PropertyItem<'program>) -> &'program [u8] {
    let name = match item {
        PropertyItem::Abstract(item) => item.variable.name,
        PropertyItem::Concrete(item) => item.variable.name,
    };

    name.strip_prefix(b"$").unwrap_or(name)
}

impl<'program> Front<'program> {
    /// The declaration of the property, where it has hooks.
    pub(super) fn declared_hooks(&self, property: &Field<'program>) -> Option<&'program HookedProperty<'program>> {
        let declared = self.classes.iter().position(|held| held.full == property.declared_by)?;

        self.members_of(declared).into_iter().find_map(|(_, member)| match member {
            ClassLikeMember::Property(Property::Hooked(hooked)) if item_name(&hooked.item) == property.name => {
                Some(hooked)
            }
            _ => None,
        })
    }

    /// Whether the compiler takes the hooks: a `get` or a `set` with a body, on a property that no class above or below
    /// declares again.
    pub(super) fn takes_hooks(&self, declared: usize, hooked: &HookedProperty<'program>) -> bool {
        let name = item_name(&hooked.item);
        let sets = hooked.hook_list.hooks.iter().all(|hook| {
            let named = hook.name.value.eq_ignore_ascii_case(b"set") || hook.name.value.eq_ignore_ascii_case(b"get");
            named && hook.ampersand.is_none() && matches!(hook.body, PropertyHookBody::Concrete(_))
        });
        let holds_one = |held: usize| {
            self.members_of(held).into_iter().any(|(_, member)| match member {
                ClassLikeMember::Property(Property::Plain(property)) => {
                    property.items.iter().any(|item| item_name(item) == name)
                }
                ClassLikeMember::Property(Property::Hooked(property)) => item_name(&property.item) == name,
                _ => false,
            })
        };
        let again = (0..self.classes.len()).any(|other| {
            let related = self.closure(other).contains(&declared) || self.closure(declared).contains(&other);

            other != declared && self.classes[other].class.is_some() && related && holds_one(other)
        });

        sets && !again && !hooked.modifiers.iter().any(Modifier::is_static) && hooked.behaviors.is_none()
    }

    /// The `set` hook that a write of the property calls, which is none inside that hook on `$this`.
    fn set_hook(
        &self,
        object: &mir::Expression,
        property: &Field<'program>,
    ) -> Option<&'program PropertyHook<'program>> {
        let own = matches!(object, mir::Expression::Local(mir::Local(0)));
        // A text runs its hooks through the methods `hooks` declares.
        if self.script || own && self.writing_hook == Some(property.name) {
            return None;
        }

        hook_named(self.declared_hooks(property)?, b"set")
    }

    /// Whether a read of the property calls its `get` hook, which a read inside that hook on `$this` does not.
    pub(super) fn reads_hook(&self, object: &mir::Expression, property: &Field<'program>) -> bool {
        let own = matches!(object, mir::Expression::Local(mir::Local(0)));
        if self.script || own && self.writing_hook == Some(property.name) {
            return false;
        }

        self.declared_hooks(property).and_then(|hooked| hook_named(hooked, b"get")).is_some()
    }

    /// The call of the property's `get` hook on the object, which gives the property's value.
    pub(super) fn hook_read(&mut self, object: mir::Expression, property: &Field<'program>) -> mir::Expression {
        let declared = self.classes.iter().position(|held| held.full == property.declared_by);
        let declared = declared.unwrap_or(self.class);
        let function = self.function_of(declared, &[GET_HOOK, property.name].concat());

        mir::Expression::Call(function, vec![object])
    }

    /// Whether the property's `set` hook writes the property on every run: `set => expression`, or a block with the
    /// write as one of its own statements.
    pub(super) fn hook_writes(&self, property: &Field<'program>) -> bool {
        let Some(hook) = self.declared_hooks(property).and_then(|hooked| hook_named(hooked, b"set")) else {
            return false;
        };
        match &hook.body {
            PropertyHookBody::Concrete(PropertyHookConcreteBody::Expression(_)) => true,
            PropertyHookBody::Concrete(PropertyHookConcreteBody::Block(block)) => {
                block.statements.iter().any(|statement| {
                    let Statement::Expression(statement) = statement else {
                        return false;
                    };
                    let Expression::Assignment(assignment) = statement.expression else {
                        return false;
                    };
                    let Expression::Access(Access::Property(access)) = assignment.lhs else {
                        return false;
                    };

                    assignment.operator.is_assign()
                        && is_this(access.object)
                        && matches!(&access.property, ClassLikeMemberSelector::Identifier(name) if name.value == property.name)
                })
            }
            PropertyHookBody::Abstract(_) => false,
        }
    }

    /// The statement that writes the property where the code may, and throws where a `readonly` or a narrower `set`
    /// keeps it from that.
    pub(super) fn property_changed(
        &mut self,
        body: &mut Body,
        object: mir::Expression,
        (id, index): (mir::ClassId, usize),
        property: &Field<'program>,
        value: mir::Expression,
    ) -> mir::Statement {
        let Some(why) = self.kept_from(property) else {
            return self.property_written(object, id, index, property, value);
        };
        let Some(thrower) = self.class_named(super::unset::THROWER) else {
            return self.property_written(object, id, index, property, value);
        };
        self.raises = true;
        let held = body.temporary((Type::Object, Some(self.used[id.0].declared)));
        let given = body.temporary(property.kind);
        let thrown = mir::Expression::Call(self.function_of(thrower, b"write"), vec![mir::Expression::Text(why)]);
        let thrown = vec![mir::Statement::Evaluate(thrown)];
        let mut ran = vec![mir::Statement::Set(held, object), mir::Statement::Set(given, value)];
        if property.writers == ONCE && self.may_be_unset(property) {
            let write =
                self.property_written(mir::Expression::Local(held), id, index, property, mir::Expression::Local(given));
            let condition = self.is_written(mir::Expression::Local(held), (id, index), property);
            ran.push(mir::Statement::If { condition, then: thrown, otherwise: vec![write] });
        } else {
            ran.extend(thrown);
        }

        mir::Statement::Evaluate(mir::Expression::Around(ran, Box::new(mir::Expression::Null(Type::Mixed)), Vec::new()))
    }

    /// Why this code may not write the property, or may not once something has written it, for a `readonly` one.
    fn kept_from(&self, property: &Field<'_>) -> Option<Vec<u8>> {
        // A text's writes are checked as they run.
        if self.script || property.name.is_empty() {
            return None;
        }
        let scope = self.enclosing.class.as_slice();
        let related = || {
            let holds = |above: &[u8], below: &[u8]| {
                self.class_named(below).is_some_and(|below| {
                    self.closure(below).into_iter().any(|class| self.classes[class].full.eq_ignore_ascii_case(above))
                })
            };

            holds(property.declared_by, scope) || holds(scope, property.declared_by)
        };
        let word = match property.writers {
            ONCE => {
                let restores = [b"__construct()".as_slice(), b"__clone()", b"__unserialize()", b"__wakeup()"];
                let method = self.enclosing.written.rsplit(|byte| *byte == b':').next().unwrap_or_default();
                let starts = restores.iter().any(|name| method.eq_ignore_ascii_case(name));
                if starts && related() {
                    return None;
                }
                "readonly"
            }
            2 if !scope.eq_ignore_ascii_case(property.declared_by) => "private(set)",
            1 if !related() => "protected(set)",
            _ => return None,
        };
        let from = match (property.writers, scope) {
            (ONCE, _) => Vec::new(),
            (_, b"") => b" from global scope".to_vec(),
            (_, scope) => [b" from scope ", shown(scope)].concat(),
        };

        Some([b"Cannot modify ", word.as_bytes(), b" property ", &named(property), &from].concat())
    }

    /// The statement that writes the property: through its `set` hook, where it has one.
    pub(super) fn property_written(
        &mut self,
        object: mir::Expression,
        id: mir::ClassId,
        index: usize,
        property: &Field<'program>,
        value: mir::Expression,
    ) -> mir::Statement {
        let declared = self.classes.iter().position(|held| held.full == property.declared_by);
        match declared.filter(|_| self.set_hook(&object, property).is_some()) {
            Some(declared) => {
                let function = self.function_of(declared, &[SET_HOOK, property.name].concat());

                mir::Statement::Evaluate(mir::Expression::Call(function, vec![object, value]))
            }
            None if self.celled(property) => {
                let field = mir::Expression::Field(Box::new(object), id, index);
                let given = vec![field, boxed(property.kind.0, value)];

                mir::Statement::Evaluate(mir::Expression::Runtime("sharp_shared_set", Type::Bool, given))
            }
            None => {
                let value = Box::new(self.stored(property, value));

                mir::Statement::Evaluate(mir::Expression::SetField(Box::new(object), id, index, value))
            }
        }
    }

    /// The hook as a function that throws where it runs, for what this program does not compile yet.
    pub(super) fn refused_hook(
        &mut self,
        class: usize,
        name: &[u8],
        unsupported: Unsupported,
    ) -> Result<mir::Function, Unsupported> {
        let (word, sets) = match name.strip_prefix(SET_HOOK) {
            Some(word) => (word, true),
            None => (name.strip_prefix(GET_HOOK).unwrap_or(name), false),
        };
        let id = self.use_class(class)?;
        let Some(index) = self.property_at(id, word) else {
            return Err(unsupported);
        };
        let kind = self.used[id.0].properties[index].kind;
        let mut body = Body::default();
        body.temporary((Type::Object, Some(class)));
        if sets {
            body.temporary(kind);
        }
        let returns = (!sets).then_some(kind);
        let hook: &[u8] = if sets { b"::set" } else { b"::get" };
        let called = [self.classes[class].full, b"::$", word, hook].concat();
        let message = [unsupported.construct.as_bytes(), b" is not compiled yet, in ", &called, b"."].concat();
        let line = self.line_at(unsupported.offset);
        let thrown = self.error_made(b"Error", line, mir::Expression::Text(message))?;
        let parameters = body.locals.len();

        Ok(self.written(class, name, parameters, body, returns, vec![mir::Statement::Throw(thrown)]))
    }

    /// The function `SET_HOOK` names, which takes the object and the value written.
    pub(super) fn set_hook_function(&mut self, class: usize, name: &[u8]) -> Result<mir::Function, Unsupported> {
        let id = self.use_class(class)?;
        let written = name.strip_prefix(SET_HOOK).unwrap_or(name);
        let found = self.property_at(id, written);
        let found = found.map(|index| (index, std::rc::Rc::clone(&self.used[id.0].properties[index])));
        let Some((index, property)) = found else {
            return Err(self.unsupported("A property the class does not declare"));
        };
        let hook = self.declared_hooks(&property).and_then(|hooked| hook_named(hooked, b"set"));
        let Some((hook, PropertyHookBody::Concrete(concrete))) = hook.map(|hook| (hook, &hook.body)) else {
            return Err(self.unsupported("A property with hooks"));
        };
        let mut body = Body::default();
        let this = body.temporary((Type::Object, Some(class)));
        body.names.insert(b"$this".to_vec(), this);
        body.set.insert(b"$this".to_vec());
        let mut statements = Vec::new();
        let parameter = hook.parameter_list.as_ref().and_then(|list| list.parameters.iter().next());
        match parameter {
            Some(parameter) => {
                // A hook may take more types than the property holds, which the compiler does not pass yet.
                if let Some(hint) = &parameter.hint
                    && self.kind(parameter, Some(hint))? != property.kind
                {
                    return self.refuse(parameter, "A `set` hook that takes another type than its property");
                }

                self.store(&mut body, parameter, parameter.variable.name, property.kind)?
            }
            None => self.store(&mut body, hook, b"$value", property.kind)?,
        };

        let outer = self.writing_hook.replace(property.name);
        match concrete {
            PropertyHookConcreteBody::Block(block) => {
                for statement in block.statements.iter() {
                    self.statement(&mut body, statement, &mut statements)?;
                }
            }
            // `set => expression` writes what the expression gives.
            PropertyHookConcreteBody::Expression(short) => {
                let value = self.value_as(&mut body, short.expression, property.kind, UNTOLD)?;
                let object = Box::new(mir::Expression::Local(this));
                let value = mir::Expression::SetField(object, id, index, Box::new(self.stored(&property, value)));
                statements.push(mir::Statement::Evaluate(value));
            }
        }
        self.writing_hook = outer;

        Ok(self.written(class, name, 2, body, None, statements))
    }

    /// The function `GET_HOOK` names, which takes the object and gives the property's value.
    pub(super) fn get_hook_function(&mut self, class: usize, name: &[u8]) -> Result<mir::Function, Unsupported> {
        let id = self.use_class(class)?;
        let written = name.strip_prefix(GET_HOOK).unwrap_or(name);
        let found = self.property_at(id, written);
        let found = found.map(|index| (index, std::rc::Rc::clone(&self.used[id.0].properties[index])));
        let Some((_, property)) = found else {
            return Err(self.unsupported("A property the class does not declare"));
        };
        let hook = self.declared_hooks(&property).and_then(|hooked| hook_named(hooked, b"get"));
        let Some((hook, PropertyHookBody::Concrete(concrete))) = hook.map(|hook| (hook, &hook.body)) else {
            return Err(self.unsupported("A property with hooks"));
        };
        if hook.parameter_list.is_some() {
            return self.refuse(hook, "A `get` hook with parameters");
        }
        let mut body = Body { returns: Some(property.kind), ..Body::default() };
        let this = body.temporary((Type::Object, Some(class)));
        body.names.insert(b"$this".to_vec(), this);
        body.set.insert(b"$this".to_vec());
        let mut statements = Vec::new();

        let outer = self.writing_hook.replace(property.name);
        let written = match concrete {
            PropertyHookConcreteBody::Block(block) => {
                block.statements.iter().try_for_each(|statement| self.statement(&mut body, statement, &mut statements))
            }
            // `get => expression` gives what the expression gives.
            PropertyHookConcreteBody::Expression(short) => {
                self.value_as(&mut body, short.expression, property.kind, UNTOLD).map(|value| {
                    statements.push(mir::Statement::Return(Some(value)));
                })
            }
        };
        self.writing_hook = outer;
        written?;

        Ok(self.written(class, name, 1, body, Some(property.kind), statements))
    }
}
