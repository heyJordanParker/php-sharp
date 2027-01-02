//! A class that extends a class. It holds the fields of each class above it first, so a method of one of them runs on
//! its objects. A `virtual` or `abstract` method takes a slot in every class's table, which each override fills.

use std::sync::Arc;

use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::object::TObject;
use mago_hash::HashMap;
use mago_names::binding::Binding;
use mago_span::HasSpan;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ConstructorInitializer;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::Sequence;

use super::BUILT;
use super::Body;
use super::CONSTRUCTOR;
use super::Concrete;
use super::Declared;
use super::DeclaredMethod;
use super::Front;
use super::Instance;
use super::Signature;
use super::Signatures;
use super::Slot;
use super::Specialization;
use super::Tables;
use super::Unsupported;
use super::Use;
use super::signature;
use crate::mir;

/// Whether a method with these modifiers can be overridden or overrides one, and whether it has no body.
pub(super) fn dispatch(modifiers: &Sequence<'_, Modifier<'_>>) -> (bool, bool) {
    let has = |wanted: fn(&Modifier<'_>) -> bool| modifiers.iter().any(wanted);
    let is_abstract = has(|modifier| matches!(modifier, Modifier::Abstract(_)));
    let is_virtual = is_abstract || has(|modifier| matches!(modifier, Modifier::Virtual(_) | Modifier::Override(_)));

    (is_virtual, is_abstract)
}

/// The class `key` names, then each class above it.
pub(super) fn lineage<'templates>(
    templates: &'templates HashMap<Vec<u8>, Declared>,
    key: &[u8],
) -> Vec<&'templates Declared> {
    let mut found = Vec::new();
    let mut next = templates.get(key);
    while let Some(class) = next {
        found.push(class);
        next = class.base.as_ref().and_then(|base| templates.get(base));
    }

    found
}

/// Every class's key, each class after the one it extends.
fn base_first(templates: &HashMap<Vec<u8>, Declared>) -> Vec<Vec<u8>> {
    let mut keys: Vec<Vec<u8>> = templates.keys().cloned().collect();
    keys.sort_by_cached_key(|key| (lineage(templates, key).len(), key.clone()));

    keys
}

/// Gives each class that extends one the fields and the interfaces of those above it, and a class that declares no
/// constructor the parameters of its base's.
pub(super) fn flatten(templates: &mut HashMap<Vec<u8>, Declared>) -> Result<(), String> {
    let refused = |class: &Declared, what: &str| {
        Err(format!("`{}` extends {what}, which is not compiled yet.", String::from_utf8_lossy(&class.key)))
    };
    let mut bases = Vec::new();
    for class in templates.values() {
        let Some((base, _)) = class.implements.iter().find(|(base, _)| templates.contains_key(base)) else {
            continue;
        };
        let above = &templates[base];
        if !above.type_parameters.is_empty() {
            return refused(class, "a generic class");
        }
        if above.exception.is_some() {
            return refused(class, "an exception class the program declares");
        }
        bases.push((class.key.clone(), base.clone()));
    }
    for (key, base) in bases {
        if let Some(class) = templates.get_mut(&key) {
            class.implements.retain(|(held, _)| *held != base);
            class.base = Some(base);
        }
    }
    compute_abstract_fields(templates);
    for key in base_first(templates) {
        let class = &templates[&key];
        let Some(above) = class.base.as_ref().map(|base| &templates[base]) else {
            continue;
        };
        let stored = |name: &[u8]| above.fields.iter().any(|(field, _)| field == name);
        let declares = |name: &[u8]| {
            lineage(templates, &above.key).iter().any(|above| above.methods.iter().any(|method| method.name == name))
        };
        // Every class of a family with a `didSet` marks an object as built in the one field, and a property that takes
        // the place of an `abstract` one is held in its field.
        let taken = |name: &Vec<u8>| above.abstract_fields.contains(name) && !class.abstract_fields.contains(name);
        let own: Vec<_> = class
            .fields
            .iter()
            .filter(|(name, _)| !((name == BUILT && stored(name)) || (stored(name) && taken(name))))
            .cloned()
            .collect();
        if own.iter().any(|(name, _)| stored(name) || declares(name))
            || class.methods.iter().any(|method| stored(&method.name))
        {
            return refused(class, "a class whose stored property it declares again");
        }
        let still = |name: &&Vec<u8>| !class.fields.iter().any(|(field, _)| field == *name);
        let abstracts: Vec<_> =
            above.abstract_fields.iter().filter(still).chain(&class.abstract_fields).cloned().collect();
        let fields = [above.fields.as_slice(), &own].concat();
        let mut implements = class.implements.clone();
        let named = |held: &[u8]| class.implements.iter().any(|(own, _)| own == held);
        implements.extend(above.implements.iter().filter(|(held, _)| !named(held)).cloned());
        let inherited = above.methods.iter().find(|method| method.name == CONSTRUCTOR).cloned();
        let reflected = above.reflected.clone();
        if let Some(class) = templates.get_mut(&key) {
            class.fields = fields;
            class.abstract_fields = abstracts;
            class.implements = implements;
            if !class.constructs {
                class.methods.retain(|method| method.name != CONSTRUCTOR);
                class.methods.extend(inherited);
                class.reflected = reflected;
            }
        }
    }

    Ok(())
}

/// Has a class that declares an `abstract` property hold no field for it where the classes that extend it work it out: the
/// property is an `abstract` method then, which each of them overrides.
fn compute_abstract_fields(templates: &mut HashMap<Vec<u8>, Declared>) {
    let mut computed = Vec::new();
    for class in templates.values() {
        for name in &class.abstract_fields {
            let mut below = templates.iter().filter(|(key, _)| **key != class.key && is_a(templates, key, &class.key));
            let stores = |other: &Declared| other.fields.iter().any(|(field, _)| field == name);
            let body = |other: &Declared| other.methods.iter().find(|method| method.name == *name).cloned();
            if below.clone().any(|(_, other)| stores(other)) {
                continue;
            }
            if let Some(method) = below.find_map(|(_, other)| body(other)) {
                computed.push((class.key.clone(), DeclaredMethod { is_abstract: true, is_virtual: true, ..method }));
            }
        }
    }
    for (key, method) in computed {
        if let Some(class) = templates.get_mut(&key) {
            class.fields.retain(|(name, _)| *name != method.name);
            class.abstract_fields.retain(|name| *name != method.name);
            class.methods.push(method);
        }
    }
}

/// Numbers the slot of each `virtual` or `abstract` method, after the slots of the interfaces, and names it by every
/// class that has the method.
pub(super) fn slots(
    templates: &HashMap<Vec<u8>, Declared>,
    slots: &mut HashMap<(Instance, Vec<u8>), Slot>,
) -> Result<(), String> {
    let mut next = slots.len();
    for key in base_first(templates) {
        let above = lineage(templates, &key);
        for class in &above {
            for method in class.methods.iter().filter(|method| method.is_virtual && !method.is_static) {
                let of = |key: &[u8]| (Instance { class: key.to_vec(), arguments: Vec::new() }, method.name.clone());
                let named = of(&key);
                if slots.contains_key(&named) {
                    continue;
                }
                let unknown = || format!("`{}` is not compiled yet.", String::from_utf8_lossy(&method.name));
                // A generic method has no slot: its call runs the one method `only_implementation` finds.
                if !method.type_parameters.is_empty() {
                    continue;
                }
                if method.variadic {
                    return Err(unknown());
                }
                let first =
                    above.iter().rev().find(|class| class.methods.iter().any(|other| other.name == method.name));
                let shared = first.and_then(|first| slots.get(&of(&first.key))).cloned();
                let slot = match shared {
                    Some(slot) => slot,
                    // No class extends a generic one, so none overrides its methods.
                    None if !class.type_parameters.is_empty() => continue,
                    None => {
                        let taken = signature(method, Vec::new(), mir::FunctionId(0)).ok_or_else(unknown)?;
                        next += 1;

                        Slot { index: next - 1, parameters: taken.parameters, returns: taken.returns }
                    }
                };
                slots.insert(named, slot);
            }
        }
    }

    Ok(())
}

/// The method of `instance` that `name` runs, its own or the nearest one above it.
pub(super) fn implementation<'signatures>(
    templates: &HashMap<Vec<u8>, Declared>,
    signatures: &'signatures Signatures,
    instance: &Instance,
    name: &[u8],
) -> Option<&'signatures Arc<Signature>> {
    lineage(templates, &instance.class).into_iter().find_map(|class| {
        let instance = if class.key == instance.class {
            instance.clone()
        } else {
            Instance { class: class.key.clone(), arguments: Vec::new() }
        };

        signatures.get(&(instance, name.to_vec(), Vec::new()))
    })
}

/// The class whose method a call of `name` on `class` runs when the method is generic and `virtual` or `abstract`:
/// the one class that has a body for it, among `class` and those that extend it. It is `class` for any other method,
/// and none when more than one class has a body the call may run.
pub(super) fn only_implementation(
    templates: &HashMap<Vec<u8>, Declared>,
    class: &[u8],
    name: &[u8],
) -> Option<Vec<u8>> {
    let dispatched = declaration(templates, class, name)
        .is_some_and(|(_, method)| method.is_virtual && !method.type_parameters.is_empty());
    if !dispatched {
        return Some(class.to_vec());
    }
    let mut bodies = templates.keys().filter(|key| is_a(templates, key, class)).filter_map(|key| {
        declaration(templates, key, name).filter(|(_, method)| !method.is_abstract).map(|(found, _)| found.key.clone())
    });
    let first = bodies.next()?;

    bodies.all(|other| other == first).then_some(first)
}

/// Whether `key` is `class` or extends it.
pub(super) fn is_a(templates: &HashMap<Vec<u8>, Declared>, key: &[u8], class: &[u8]) -> bool {
    lineage(templates, key).iter().any(|found| found.key == class)
}

/// Whether the class or one above it declares `name` with no body.
pub(super) fn leaves_abstract(templates: &HashMap<Vec<u8>, Declared>, key: &[u8], name: &[u8]) -> bool {
    lineage(templates, key)
        .iter()
        .any(|class| class.methods.iter().any(|method| method.name == name && method.is_abstract))
}

/// The slot of the `virtual` or `abstract` method `name` of the class `class`.
pub(super) fn virtual_slot<'tables>(tables: &'tables Tables, class: &[u8], name: &[u8]) -> Option<&'tables Slot> {
    let of = Instance { class: class.to_vec(), arguments: Vec::new() };

    tables.slots.get(&(of, name.to_vec()))
}

/// The nearest declaration of the method or computed property `name`, in the class `key` or above it.
pub(super) fn declaration<'templates>(
    templates: &'templates HashMap<Vec<u8>, Declared>,
    key: &[u8],
    name: &[u8],
) -> Option<(&'templates Declared, &'templates DeclaredMethod)> {
    lineage(templates, key)
        .into_iter()
        .find_map(|class| class.methods.iter().find(|method| method.name == name).map(|method| (class, method)))
}

impl<'program> Front<'program, '_> {
    /// The class `expression` names: a class by its name, or a type parameter by the one it is compiled for.
    pub(super) fn named_class(&self, body: &Body<'_>, expression: &Expression<'_>) -> Option<Instance> {
        // `Counter<Order>`, which names a generic class with its type arguments.
        if let Expression::GenericClass(generic) = expression {
            let named = self.named_class(body, generic.class)?;
            let scope: Vec<Vec<u8>> = body.arguments.iter().map(|(parameter, _)| parameter.clone()).collect();
            let arguments = generic
                .type_arguments
                .arguments
                .iter()
                .map(|hint| self.written(hint, &scope).ok()?.with(body.arguments))
                .collect::<Option<_>>()?;

            return Some(Instance { class: named.class, arguments });
        }
        // `Self` is the class a late method runs for, else the class it is written in.
        if let Expression::Self_(keyword) = expression {
            let enclosing = || self.enclosing(keyword.span.start.offset);

            return self
                .late_self
                .borrow()
                .clone()
                .or_else(|| Some(Instance { class: enclosing()?, arguments: Vec::new() }));
        }
        let Expression::ConstantAccess(name) = expression else {
            return None;
        };
        match self.checked.names().binding(&name.name) {
            Some(Binding::Class) => {
                let class = self.checked.names().get(&name.name).to_ascii_lowercase();

                Some(Instance { class, arguments: Vec::new() })
            }
            Some(Binding::TypeParameter { .. }) => {
                let written = self.checked.names().get(&name.name);
                let (_, argument) = body.arguments.iter().rev().find(|(parameter, _)| parameter == written)?;
                match argument {
                    Concrete::Object(instance) => Some(instance.clone()),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The slot a call of `name` on `object`, whose method the class or interface `class` declares, runs through. A
    /// class that declares no `name` takes an interface's default body through that interface's slot.
    pub(super) fn called_slot(
        &self,
        body: &Body<'_>,
        class: &[u8],
        object: Option<&Expression<'_>>,
        name: &[u8],
    ) -> Option<Slot> {
        let tables = body.tables;
        let interface = tables.interfaces.contains_key(class);
        if !interface {
            if let Some(slot) = virtual_slot(tables, class, name) {
                self.dispatched(tables, class, name);

                return Some(slot.clone());
            }
            if declaration(&tables.templates, class, name).is_some() {
                return None;
            }
        }
        let mut held = vec![self.class_of(body, object?)?];
        held.extend(self.also_of(body, object?));

        held.iter()
            .flat_map(|of| Self::implemented_by(tables, of))
            .filter(|found| !interface || found.class == class)
            .find_map(|found| self.slot(tables, &found, name))
    }

    /// The other classes and interfaces the checker found `expression` to be an object of, when its type is an
    /// intersection of them.
    fn also_of(&self, body: &Body<'_>, expression: &Expression<'_>) -> Vec<Instance> {
        let found = self.checked.types().expression_type(expression);
        let Some(object) = found.get_single_named_object() else {
            return Vec::new();
        };

        object
            .intersection_types
            .iter()
            .flatten()
            .filter_map(|atomic| match atomic {
                TAtomic::Object(TObject::Named(other)) => {
                    Some(Instance { class: other.name.as_bytes().to_ascii_lowercase(), arguments: Vec::new() })
                }
                _ => None,
            })
            .filter(|instance| body.tables.interfaces.contains_key(&instance.class))
            .collect()
    }

    /// Marks as called each method a call of `class`'s slot `name` may run that is compiled only where it is called.
    fn dispatched(&self, tables: &Tables, class: &[u8], name: &[u8]) {
        let overrides = |template: &Declared| {
            template.methods.iter().any(|method| {
                method.name == name && method.when_used && !method.is_static && method.type_parameters.is_empty()
            })
        };
        for (key, template) in &tables.templates {
            if overrides(template) && is_a(&tables.templates, key, class) {
                let instance = Instance { class: key.clone(), arguments: Vec::new() };
                self.used.borrow_mut().insert(Specialization(Use::Method(instance, name.to_vec(), Vec::new())));
            }
        }
    }

    /// The object of the running method, as an object of the class its class extends.
    pub(super) fn base_of(&self, body: &Body<'_>) -> Option<(mir::Expression, Instance)> {
        let (local, instance) = body.this.as_ref()?;
        let base = body.tables.templates.get(&instance.class)?.base.clone()?;

        Some((mir::Expression::Local(*local), Instance { class: base, arguments: Vec::new() }))
    }

    /// The call of the base's constructor that a constructor makes: `: super(…)`, or, for a class that declares none,
    /// the parameters it was given.
    pub(super) fn base_constructor(
        &self,
        body: &mut Body<'_>,
        initializer: Option<&ConstructorInitializer<'program>>,
        passed: &[mir::Local],
        node: &impl HasSpan,
    ) -> Result<mir::Statement, Unsupported> {
        let tables = body.tables;
        if let Some((local, instance)) = body.this.clone()
            && tables.plain_base(&instance.class).is_some()
        {
            let mut values = vec![mir::Expression::Local(local)];
            if let Some(initializer) = initializer {
                for argument in &initializer.argument_list.arguments {
                    let Argument::Positional(argument) = argument else {
                        return self.refuse(node, "A named argument");
                    };
                    values.push(self.expression_as(body, argument.value, Some(mir::Type::Mixed))?);
                }
            } else if !passed.is_empty() {
                return self.refuse(node, "A constructor that gives its parameters to a class of plain PHP");
            }
            let child = super::plain::stub_name(&instance.class);
            self.plain.borrow_mut().insert((child.clone(), Vec::new()));

            return Ok(mir::Statement::Evaluate(mir::Expression::Runtime(
                "link new",
                mir::Type::Mixed,
                [vec![mir::Expression::Text(child)], values].concat(),
            )));
        }
        let Some((object, base)) = self.base_of(body) else {
            return self.refuse(node, "A `super(…)` or a `this(…)`");
        };
        let Some(constructor) = self.method_of(tables, &base, CONSTRUCTOR, Vec::new()) else {
            return self.refuse(node, "This base class's constructor");
        };
        if !constructor.consoles.is_empty() {
            return self.refuse(node, "A base class's constructor that takes a `Console`");
        }
        if constructor.variadic.is_some() && initializer.is_some() {
            return self.refuse(node, "A `super(…)` of a `...` constructor");
        }
        let mut values = vec![object];
        match initializer {
            Some(initializer) => {
                if !initializer.keyword.value.eq_ignore_ascii_case(b"super") {
                    return self.refuse(node, "A `this(…)`");
                }
                for (argument, kind) in initializer.argument_list.arguments.iter().zip(&constructor.parameters) {
                    let Argument::Positional(argument) = argument else {
                        return self.refuse(node, "A named argument");
                    };
                    values.push(self.expression_as(body, argument.value, Some(*kind))?);
                }
            }
            None => values.extend(passed.iter().map(|local| mir::Expression::Local(*local))),
        }
        let required = constructor.parameters.len().saturating_sub(constructor.optional.len());
        for index in values.len() - 1..constructor.parameters.len() {
            let fallback = index.checked_sub(required).and_then(|at| constructor.optional.get(at));
            let Some(value) =
                fallback.and_then(|fallback| self.filled_default(tables, fallback, constructor.parameters[index]))
            else {
                return self.refuse(node, "A call that leaves arguments out");
            };
            values.push(value);
        }

        Ok(mir::Statement::Evaluate(mir::Expression::Call(constructor.id, values)))
    }
}
