//! The hooks of a text's properties. Each runs as a method named `$property::get` or `$property::set`, which a read or a
//! write of the property by its name calls. A hook reads and writes its own property through `$this` as it is held.

use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::HookedProperty;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::Node;
use mago_syntax::cst::PropertyAccess;
use mago_syntax::cst::PropertyHook;
use mago_syntax::cst::PropertyHookBody;
use mago_syntax::cst::PropertyHookConcreteBody;
use mago_syntax::cst::PropertyItem;
use mago_syntax::cst::Variable;

use super::Body;
use super::Field;
use super::Front;
use super::script::Declaring;
use super::type_written;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

const GET: &[u8] = b"get";
const SET: &[u8] = b"set";
/// The method that says nothing holds the property, so only its hooks reach it.
const VIRTUAL: &[u8] = b"virtual";

/// The name of the method that runs the hook.
fn method(property: &[u8], hook: &[u8]) -> Vec<u8> {
    [b"$".as_slice(), property, b"::", hook].concat()
}

/// The name of the property, without its `$`.
pub(super) fn named<'arena>(property: &HookedProperty<'arena>) -> (&'arena [u8], Option<&'arena Expression<'arena>>) {
    let (name, default) = match &property.item {
        PropertyItem::Abstract(item) => (item.variable.name, None),
        PropertyItem::Concrete(item) => (item.variable.name, Some(item.value)),
    };

    (name.strip_prefix(b"$").unwrap_or(name), default)
}

/// Whether the access is `$this->name`.
fn of_this(access: &PropertyAccess<'_>, name: &[u8]) -> bool {
    matches!(access.object, Expression::Variable(Variable::Direct(variable)) if variable.name == b"$this")
        && matches!(&access.property, ClassLikeMemberSelector::Identifier(found) if found.value == name)
}

fn reaches(node: Node<'_, '_>, name: &[u8]) -> bool {
    let mut reaches_it = matches!(node, Node::PropertyAccess(access) if of_this(access, name));
    node.visit_children(&mut |child| reaches_it |= reaches(child, name));

    reaches_it
}

/// Whether the property holds a value: a hook reaches it, as `set =>` always does.
pub(super) fn backed(property: &HookedProperty<'_>) -> bool {
    let (name, _) = named(property);

    property.hook_list.hooks.iter().any(|hook| match &hook.body {
        PropertyHookBody::Concrete(PropertyHookConcreteBody::Expression(body)) => {
            hook.name.value.eq_ignore_ascii_case(SET) || reaches(Node::Expression(body.expression), name)
        }
        PropertyHookBody::Concrete(PropertyHookConcreteBody::Block(block)) => {
            block.statements.iter().any(|statement| reaches(Node::Statement(statement), name))
        }
        PropertyHookBody::Abstract(_) => false,
    })
}

impl<'program> Front<'program> {
    /// The hooked properties the class declares, its traits' among them.
    fn hooked_of(&self, class: usize) -> Vec<(usize, &'program HookedProperty<'program>)> {
        let members = self.members_of(class).into_iter();
        let hooked = members.filter_map(|(text, member)| match member {
            ClassLikeMember::Property(mago_syntax::cst::Property::Hooked(property)) => Some((text, property)),
            _ => None,
        });

        hooked.collect()
    }

    /// Whether the access is to a property that a hook of some class runs for, so the program finds it by its name. A
    /// hook's own `$this->name` is not: it reaches what the property holds.
    pub(super) fn hooked(&self, access: &PropertyAccess<'_>) -> bool {
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return false;
        };
        if !self.script || self.hook.as_deref().is_some_and(|held| of_this(access, held)) {
            return false;
        }

        (0..self.classes.len()).any(|class| {
            self.classes[class].members.iter().any(|member| {
                matches!(member, ClassLikeMember::Property(mago_syntax::cst::Property::Hooked(property))
                    if named(property).0 == name.value)
            })
        })
    }

    /// What an object holds for a hooked property, which a text takes as any value and checks where it has a type.
    pub(super) fn hooked_field(
        &self,
        member: &'program ClassLikeMember<'program>,
        property: &'program HookedProperty<'program>,
        declared_by: &'program [u8],
    ) -> Result<Field<'program>, Unsupported> {
        let (name, default) = named(property);
        let hint = property.hint.as_ref();
        self.kind(member, hint)?;
        let check = self.check_of(hint);
        let classes = match check {
            Some(_) => self.script_classes(hint)?,
            None => Vec::new(),
        };
        let modifiers = property.modifiers.as_slice();
        let private = modifiers.iter().any(|modifier| matches!(modifier, Modifier::Private(_)));
        let public = !private && !modifiers.iter().any(|modifier| matches!(modifier, Modifier::Protected(_)));
        let written = hint.map_or_else(Vec::new, type_written);

        let text = self.text;

        Ok(Field {
            name,
            kind: (Type::Mixed, None),
            default,
            text,
            public,
            private,
            writers: 0,
            declared_by,
            check,
            written,
            classes,
        })
    }

    /// Declares the method of each hook an object of the class runs: the nearest one, its own or an inherited one.
    pub(super) fn declare_hooks(
        &mut self,
        class: usize,
        id: mir::ClassId,
        methods: &mut Vec<Declaring>,
    ) -> Result<(), Unsupported> {
        let mut seen: Vec<Vec<u8>> = Vec::new();
        let mut at = Some(class);
        while let Some(held) = at {
            for (_, property) in self.hooked_of(held) {
                let (name, _) = named(property);
                let virtual_one = (!backed(property)).then_some(VIRTUAL);
                let hooks = property.hook_list.hooks.iter();
                let concrete = hooks.filter(|hook| matches!(hook.body, PropertyHookBody::Concrete(_)));
                let written: Vec<_> = concrete.map(|hook| hook.name.value).chain(virtual_one).collect();
                for hook in written {
                    let called = method(name, &hook.to_ascii_lowercase());
                    if seen.contains(&called) {
                        continue;
                    }
                    seen.push(called.clone());
                    methods.push(Declaring {
                        class: id,
                        function: self.function_of(held, &called),
                        name: called,
                        visibility: 0,
                        instance: true,
                        declared_by: self.classes[held].full.to_vec(),
                    });
                }
            }
            at = self.parent_of(held)?;
        }

        Ok(())
    }

    /// Writes the methods a read or a write by name calls for the hooked properties of a used class that is compiled,
    /// each of which runs the hook that compiled code calls.
    pub(super) fn reach_hooks(&mut self, place: usize) {
        let declared = self.used[place].declared;
        let mut seen: Vec<Vec<u8>> = Vec::new();
        for held in self.closure(declared) {
            for (_, property) in self.hooked_of(held) {
                let (name, _) = named(property);
                let hooks = property.hook_list.hooks.iter().map(|hook| hook.name.value.to_ascii_lowercase());
                let virtual_one = (!backed(property)).then(|| VIRTUAL.to_vec());
                for hook in hooks.chain(virtual_one) {
                    let called = method(name, &hook);
                    if seen.contains(&called) {
                        continue;
                    }
                    seen.push(called.clone());
                    let function = self.function_of(held, &called);
                    let inherited = &mut self.used[place].inherited;
                    if held != declared && !inherited.iter().any(|(_, held)| *held == function) {
                        inherited.push((called, function));
                    }
                }
            }
        }
    }

    /// What such a method runs.
    pub(super) fn hook_by_name(&mut self, class: usize, name: &[u8]) -> Result<mir::Function, Unsupported> {
        let Some((text, property, hook)) = self.hook_named(class, name) else {
            return Err(self.unsupported("A property hook the class does not declare"));
        };
        self.enter((class, text));
        let mut body = Body { returns: Some((Type::Mixed, None)), ..Body::default() };
        let this = mir::Expression::Local(body.temporary((Type::Object, Some(class))));
        let id = self.use_class(class)?;
        let Some(index) = self.property_at(id, named(property).0) else {
            return Err(self.unsupported("A property the class does not declare"));
        };
        let field = std::rc::Rc::clone(&self.used[id.0].properties[index]);
        let null = mir::Expression::Null(Type::Mixed);
        let statements = match hook {
            Some(hook) if hook.name.value.eq_ignore_ascii_case(GET) => {
                let read = self.hook_read(this, &field);

                vec![mir::Statement::Return(Some(super::boxed(field.kind.0, read)))]
            }
            Some(_) => {
                let given = mir::Expression::Local(body.temporary((Type::Mixed, None)));
                let given = match field.kind {
                    (Type::Object, Some(wanted)) => self.instance(wanted, given, super::UNTOLD)?,
                    (kind, _) => {
                        let given = self.checked(field.check, given, super::UNTOLD);

                        if kind == Type::Mixed { given } else { mir::Expression::Cast(kind, Box::new(given)) }
                    }
                };
                let write = self.property_written(this, id, index, &field, given);

                vec![write, mir::Statement::Return(Some(null))]
            }
            // It only says that nothing holds the property.
            None => vec![mir::Statement::Return(Some(null))],
        };
        let parameters = body.locals.len();

        Ok(self.written(class, name, parameters, body, Some((Type::Mixed, None)), statements))
    }

    /// The hook the method's name says, with its property and the declaration whose text holds it.
    fn hook_named(
        &self,
        class: usize,
        name: &[u8],
    ) -> Option<(usize, &'program HookedProperty<'program>, Option<&'program PropertyHook<'program>>)> {
        self.hooked_of(class).into_iter().find_map(|(text, property)| {
            let held = named(property).0;
            if method(held, VIRTUAL) == name {
                return Some((text, property, None));
            }
            let mut hooks = property.hook_list.hooks.iter();
            let hook = hooks.find(|hook| method(held, &hook.name.value.to_ascii_lowercase()) == name)?;

            Some((text, property, Some(hook)))
        })
    }

    /// What the method of a hook runs.
    pub(super) fn hook_function(&mut self, class: usize, name: &[u8]) -> Result<mir::Function, Unsupported> {
        let Some((text, property, hook)) = self.hook_named(class, name) else {
            return Err(self.unsupported("A property hook the class does not declare"));
        };
        self.enter((class, text));
        let mut body = Body { returns: Some((Type::Mixed, None)), ..Body::default() };
        let this = body.temporary((Type::Object, Some(class)));
        body.names.insert(b"$this".to_vec(), this);
        body.set.insert(b"$this".to_vec());
        let null = mir::Expression::Null(Type::Mixed);
        let Some(hook) = hook else {
            return Ok(super::script::scripted(name, 1, body, Vec::new(), null));
        };
        if hook.ampersand.is_some() || hook.modifiers.iter().any(|modifier| !matches!(modifier, Modifier::Final(_))) {
            return self.refuse(hook, "A property hook by reference");
        }
        let (held, _) = named(property);
        let mut statements = Vec::new();
        let setting = hook.name.value.eq_ignore_ascii_case(SET);
        if setting {
            let of = [self.classes[class].full, b"::$", held, b"::set"].concat();
            match &hook.parameter_list {
                Some(list) => {
                    self.script_parameters(&of, &mut body, list, &mut statements)?;
                }
                None => {
                    self.store(&mut body, hook, b"$value", (Type::Mixed, None))?;
                }
            }
        } else if !hook.name.value.eq_ignore_ascii_case(GET) {
            return self.refuse(hook, "A property hook other than `get` and `set`");
        }
        let parameters = body.locals.len();
        let outer = self.hook.replace(held.to_vec());
        let written = self.hook_body(&mut body, class, property, hook, &mut statements);
        self.hook = outer;
        written?;

        // The program declares a compiled class's method from the class its function's name starts with.
        let called = if self.script { name.to_vec() } else { [self.classes[class].full, b"::", name].concat() };

        Ok(super::script::scripted(&called, parameters, body, statements, null))
    }

    fn hook_body(
        &mut self,
        body: &mut Body,
        class: usize,
        property: &'program HookedProperty<'program>,
        hook: &'program PropertyHook<'program>,
        statements: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let setting = hook.name.value.eq_ignore_ascii_case(SET);
        match &hook.body {
            PropertyHookBody::Concrete(PropertyHookConcreteBody::Block(block)) => {
                for statement in self.leading_globals(body, block.statements.as_slice(), statements)? {
                    self.statement(body, statement, statements)?;
                }
            }
            PropertyHookBody::Concrete(PropertyHookConcreteBody::Expression(expression)) => {
                let mut value = self.value_of(body, expression.expression, Type::Mixed)?;
                if !setting {
                    statements.push(mir::Statement::Return(Some(value)));
                    return Ok(());
                }
                let (held, _) = named(property);
                let id = self.use_class(class)?;
                let Some(index) = self.property_at(id, held) else {
                    return self.refuse(hook, "A property the class does not declare");
                };
                let field = std::rc::Rc::clone(&self.used[id.0].properties[index]);
                if let Some(mask) = field.check {
                    value = self.check(mask, value, super::UNTOLD);
                    if let mir::Expression::Checked(.., classes) = &mut value {
                        classes.clone_from(&field.classes);
                    }
                }
                let object = Box::new(mir::Expression::Local(mir::Local(0)));
                let set = mir::Expression::SetField(object, id, index, Box::new(value));
                statements.push(mir::Statement::Evaluate(set));
            }
            PropertyHookBody::Abstract(_) => return self.refuse(hook, "A property hook with no body"),
        }

        Ok(())
    }

    /// The `__PROPERTY__` of the hook being written, which is empty outside one.
    pub(super) fn hook_property(&self) -> Vec<u8> {
        self.hook.clone().unwrap_or_default()
    }
}
