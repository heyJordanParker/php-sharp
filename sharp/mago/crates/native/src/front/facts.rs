//! What each class's declaration states, which the members of `ClassMembers` read of a class value, spec section 25:
//! one record for each class value, written into the program as constant data.

use std::collections::BTreeMap;

use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Instantiation;
use mago_syntax::cst::TypeParameterList;

use super::Body;
use super::CONSTRUCTOR;
use super::Concrete;
use super::Declared;
use super::Front;
use super::Instance;
use super::Kind;
use super::Tables;
use super::Unsupported;
use super::Written;
use super::bound;
use super::closure;
use super::enum_of;
use super::inheritance::is_a;
use super::reflect::by_text;
use super::type_of::Declarations;
use super::type_of::type_text;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

const ENUM_CASES: &str = "enumCases";

const ABSTRACT: u64 = 1;
const INTERFACE: u64 = 2;
const STRUCT: u64 = 4;
const ENUM: u64 = 8;
const GENERIC: u64 = 16;

impl<'program> Front<'_, 'program> {
    /// Each type parameter's bound, `Any?` where none is written, or none for one that is not compiled.
    pub(super) fn bounds_of(
        &self,
        list: Option<&TypeParameterList<'program>>,
        scope: &[Vec<u8>],
    ) -> Vec<Option<Written>> {
        let parameters = list.iter().flat_map(|list| list.parameters.iter());

        parameters
            .map(|parameter| match &parameter.bound {
                None => Some(Written::Nullable(Box::new(Written::Value(Type::Mixed)))),
                Some(bound) => self.written(&bound.hint, scope).ok(),
            })
            .collect()
    }

    /// The call of the member `name` of `ClassMembers` on the class value `object` holds, when it reads a fact of the
    /// class's record.
    pub(super) fn class_fact(
        &self,
        body: &mut Body<'_>,
        name: &[u8],
        object: &Expression<'program>,
        argument: Option<&Expression<'program>>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        if let Some(argument) = argument {
            // The text the compiler gives the library is a class value already.
            if name == b"classValue" {
                return self.expression(body, argument).map(Some);
            }
            if name == b"method" {
                return self.method_list(body, object, Some(argument)).map(Some);
            }
            if name == b"property" || name == b"field" {
                return self.member_list(body, name, object, Some(argument)).map(Some);
            }
            if name != b"withTag" {
                return Ok(None);
            }
            let value = self.expression(body, object)?;
            let tag = self.expression(body, argument)?;
            let arguments = vec![mir::Expression::Facts, value, tag];

            return Ok(Some(mir::Expression::Runtime("sharp_class_with_tag", Type::Text.maybe(), arguments)));
        }
        if name == b"enumCases" {
            return self.enum_cases(body, object).map(Some);
        }
        if name == b"properties" || name == b"fields" {
            return self.member_list(body, name, object, None).map(Some);
        }
        if name == b"methods" {
            return self.method_list(body, object, None).map(Some);
        }
        if name == b"constants" {
            return self.constant_list(body, object).map(Some);
        }
        if name == b"constructor" {
            return self.constructor_of(body, object).map(Some);
        }
        // These read the class value's text alone.
        let read = match name {
            b"isNullable" => Some(("sharp_class_is_nullable", Type::Bool)),
            b"nonNullable" => Some(("sharp_class_non_nullable", Type::Text)),
            b"typeArguments" => Some(("sharp_class_arguments", Type::List(Element::Counted))),
            _ => None,
        };
        if let Some((symbol, returns)) = read {
            let value = self.expression(body, object)?;

            return Ok(Some(mir::Expression::Runtime(symbol, returns, vec![value])));
        }
        let (symbol, returns, flag) = match name {
            b"isAbstract" => ("sharp_class_has", Type::Bool, Some(ABSTRACT)),
            b"isInterface" => ("sharp_class_has", Type::Bool, Some(INTERFACE)),
            b"isStruct" => ("sharp_class_has", Type::Bool, Some(STRUCT)),
            b"isEnum" => ("sharp_class_has", Type::Bool, Some(ENUM)),
            b"baseType" => ("sharp_class_base", Type::Text.maybe(), None),
            b"enumBackingType" => ("sharp_class_backing", Type::Text.maybe(), Some(ENUM)),
            b"backingType" => ("sharp_class_backing", Type::Text.maybe(), Some(STRUCT)),
            b"variants" => ("sharp_class_variants", Type::List(Element::Counted), None),
            b"tag" => ("sharp_class_tag", Type::Text.maybe(), None),
            b"genericDefinition" => ("sharp_class_definition", Type::Text.maybe(), None),
            b"interfaces" => ("sharp_class_interfaces", Type::List(Element::Counted), None),
            _ => return Ok(None),
        };
        let tables = body.tables;
        let mut declared = tables.templates.values().chain(tables.interfaces.values());
        if name == b"interfaces" && declared.any(|declared| !gives_each_argument(declared)) {
            return self.refuse(object, "`interfaces` of a program whose generic class has this bound");
        }
        let mut arguments = vec![mir::Expression::Facts, self.expression(body, object)?];
        arguments.extend(flag.map(|flag| mir::Expression::Int(flag.cast_signed())));

        Ok(Some(mir::Expression::Runtime(symbol, returns, arguments)))
    }

    /// `new (value)(…)`, where `value` is a class value: the object of the class it names, which extends or is the
    /// class the `new` gives. Each takes the parameters of that class's `required` constructor.
    pub(super) fn new_of_value(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        value: &Expression<'program>,
        instantiation: &Instantiation<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let tables = body.tables;
        let unknown = "A `new` of a class value of this class";
        let Some(base) = self.class_of(body, expression).filter(|base| base.arguments.is_empty()) else {
            return self.refuse(expression, unknown);
        };
        if !tables.templates.contains_key(&base.class) || instantiation.initializer.is_some() {
            return self.refuse(expression, unknown);
        }
        let constructor = |instance: &Instance| {
            let class = self.info(tables, instance)?;
            let constructor = self.method_of(tables, instance, CONSTRUCTOR, Vec::new())?;
            let plain = !constructor.takes_console && constructor.variadic.is_none() && constructor.optional.is_empty();

            plain.then_some((class.id, constructor))
        };
        let Some((_, taken)) = constructor(&base) else {
            return self.refuse(expression, unknown);
        };
        let held = body.temporary(Type::Text);
        let named = mir::Expression::Assign(held, Box::new(self.expression_as(body, value, Some(Type::Text))?));
        let values = match &instantiation.argument_list {
            Some(arguments) => self.arguments(body, expression, arguments, &taken.parameters, None, &[])?,
            None if taken.parameters.is_empty() => Vec::new(),
            None => return self.refuse(expression, "A call that leaves arguments out"),
        };
        // Only an abstract class is left when no class below it matches.
        let named_class = mir::Expression::Local(held);
        let message = mir::Expression::Join(vec![
            mir::Expression::Text(b"Cannot instantiate abstract class ".to_vec()),
            named_class,
        ]);
        let message = Box::new(message);
        let error = self.at(expression, mir::Expression::Exception(mir::Exception::Error, message));
        let mut found = mir::Expression::Throw(Box::new(error), Type::Object);
        let mut candidates: Vec<&Declared> = tables
            .templates
            .values()
            .filter(|class| !class.is_abstract && is_a(&tables.templates, &class.key, &base.class))
            .collect();
        candidates.sort_by(|left, right| left.key.cmp(&right.key));
        for candidate in candidates {
            let instance = Instance { class: candidate.key.clone(), arguments: Vec::new() };
            let made = constructor(&instance).filter(|(_, made)| made.parameters == taken.parameters);
            let text = type_text(&tables.templates, &tables.interfaces, &Concrete::Object(instance));
            let (Some((class, made)), Some(text), true) = (made, text, candidate.type_parameters.is_empty()) else {
                return self.refuse(expression, "A `new` of a class value whose classes are made differently");
            };
            let same = mir::Expression::Binary(
                mir::Binary::Equal,
                Type::Text,
                Box::new(mir::Expression::Local(held)),
                Box::new(mir::Expression::Text(text)),
            );
            let new = mir::Expression::New(class, made.id, values.clone());
            found = mir::Expression::Conditional(Box::new(same), Box::new(new), Box::new(found));
        }
        let object = mir::Expression::Then(Box::new(named), Box::new(found));

        Ok(self.set_built(body, expression, object, true))
    }

    /// `value as Level` of the case an `EnumCase` holds as an `Object`: the object where its class is the enum, which
    /// no class extends, and null where it is not. None for any other `as`.
    pub(super) fn enum_of_object(
        &self,
        body: &mut Body<'_>,
        value: &Expression<'program>,
        hint: &Hint<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let tables = body.tables;
        if self.type_of(body, value)? != Type::Object {
            return Ok(None);
        }
        let Hint::Identifier(name) = hint else {
            return Ok(None);
        };
        let key = self.checked.names().get(name).to_ascii_lowercase();
        let Some(template) = tables.templates.get(&key).filter(|template| template.kind == Kind::Enum) else {
            return Ok(None);
        };
        let instance = Instance { class: template.key.clone(), arguments: Vec::new() };
        let Some(text) = type_text(&tables.templates, &tables.interfaces, &Concrete::Object(instance)) else {
            return Ok(None);
        };
        let object = self.expression(body, value)?;
        let held = body.temporary(Type::Object);
        let class = mir::Expression::ClassOf(Box::new(mir::Expression::Assign(held, Box::new(object))));
        let named = Box::new(mir::Expression::Text(text));
        let same = mir::Expression::Binary(mir::Binary::Equal, Type::Text, Box::new(class), named);
        let found = Box::new(mir::Expression::Local(held));

        Ok(Some(mir::Expression::Conditional(Box::new(same), found, Box::new(mir::Expression::Null(Type::Object)))))
    }

    /// The `EnumCase`s of the enum the class value of `object` names, in the order they are declared, and none for any
    /// other class. Each call builds them from the enums the program declares.
    fn enum_cases(&self, body: &mut Body<'_>, object: &Expression<'program>) -> Result<mir::Expression, Unsupported> {
        let value = self.expression(body, object)?;
        let function = match body.tables.reflection(ENUM_CASES) {
            Some(function) => function,
            None => self.enum_cases_function(body.tables, object)?,
        };

        Ok(mir::Expression::Call(function, vec![value]))
    }

    /// The function that gives the `EnumCase`s of the enum a class value names.
    fn enum_cases_function(
        &self,
        tables: &Tables,
        object: &Expression<'program>,
    ) -> Result<mir::FunctionId, Unsupported> {
        let case = Instance { class: b"sharp\\enumcase".to_vec(), arguments: Vec::new() };
        let class = self.info(tables, &case);
        let constructor = self.method_of(tables, &case, CONSTRUCTOR, Vec::new());
        let (Some(class), Some(constructor)) = (class, constructor) else {
            return self.refuse(object, "`enumCases` without the class `EnumCase`");
        };
        let mut arms = Vec::new();
        for template in tables.templates.values().filter(|template| template.kind == Kind::Enum) {
            let instance = Instance { class: template.key.clone(), arguments: Vec::new() };
            let text = type_text(&tables.templates, &tables.interfaces, &Concrete::Object(instance.clone()));
            let (Some(text), Some(declaring)) = (text, self.info(tables, &instance)) else {
                return self.refuse(object, "`enumCases` of this enum");
            };
            let cases = template.cases.iter().enumerate().map(|(index, (name, backing))| {
                let backing = match backing {
                    Some(mir::CaseValue::Int(value)) => {
                        mir::Expression::Boxed(Type::Int, Box::new(mir::Expression::Int(*value)))
                    }
                    Some(mir::CaseValue::Text(value)) => {
                        mir::Expression::Boxed(Type::Text, Box::new(mir::Expression::Text(value.clone())))
                    }
                    None => mir::Expression::Null(Type::Mixed),
                };
                let values =
                    vec![mir::Expression::Text(name.clone()), mir::Expression::Case(declaring.id, index), backing];

                mir::Expression::New(class.id, constructor.id, values)
            });
            arms.push((text, mir::Expression::List(Element::Counted, cases.collect())));
        }
        let none = mir::Expression::List(Element::Counted, Vec::new());
        let found = by_text(arms, mir::Local(0), &none);

        Ok(tables.reflecting(ENUM_CASES, 1, vec![Type::Text], Type::List(Element::Counted), found))
    }
}

/// The record of each class value of `made`, and of each interface, in the order of their texts.
pub(super) fn records<'instance>(
    templates: &Declarations,
    interfaces: &Declarations,
    made: impl Iterator<Item = &'instance Instance>,
) -> Vec<mir::Facts> {
    // A class value can name an interface, or a generic class's definition, which no object is made of, and `withTag`
    // gives a variant no code names.
    let named = templates.iter().filter(|(_, template)| {
        !template.type_parameters.is_empty() || template.variant.is_some() || template.value.is_some()
    });
    // A family names its variants in its own record, whether or not a program makes one of it.
    let families = templates.values().filter_map(|template| Some(&template.variant.as_ref()?.0));
    let declared: Vec<Instance> = interfaces
        .keys()
        .chain(named.map(|(key, _)| key))
        .chain(families)
        .map(|key| Instance { class: key.clone(), arguments: Vec::new() })
        .collect();
    let mut records = BTreeMap::new();
    for instance in made.cloned().chain(declared) {
        let found = templates.get(&instance.class).or_else(|| interfaces.get(&instance.class));
        let value = type_text(templates, interfaces, &Concrete::Object(instance.clone()));
        let (Some(template), Some(value)) = (found, value) else {
            continue;
        };
        // An enum whose cases carry data is an abstract class, and each of its cases a struct that extends it.
        let owner = enum_of(templates, &instance);
        let case = owner.is_some();
        let mut flags = 0;
        if template.is_abstract || (template.kind == Kind::Union && !case) {
            flags |= ABSTRACT;
        }
        if template.is_interface {
            flags |= INTERFACE;
        }
        if template.kind == Kind::Struct || case {
            flags |= STRUCT;
        }
        if template.kind == Kind::Enum {
            flags |= ENUM;
        }
        if !template.type_parameters.is_empty() {
            flags |= GENERIC;
        }
        let base =
            base_of(templates, &instance).and_then(|base| type_text(templates, interfaces, &Concrete::Object(base)));
        let listed = listed(templates, interfaces, &instance).into_iter().map(|(text, _)| text).collect();
        // A backed machine's case is a variant of its machine by its value, when no `[Tag]` family holds it.
        let variant = template.variant.clone().or_else(|| {
            let tag = match template.value.as_ref()? {
                mir::CaseValue::Int(value) => value.to_string().into_bytes(),
                mir::CaseValue::Text(value) => value.clone(),
            };

            Some((owner.as_ref()?.class.clone(), tag))
        });
        let family = variant.as_ref().and_then(|(family, _)| extended(templates, interfaces, template, family));
        let tag = variant.map(|(_, tag)| tag);
        let record = mir::Facts {
            value: value.clone(),
            flags,
            base,
            backing: backing(template),
            family,
            tag,
            interfaces: listed,
            variants: Vec::new(),
        };
        records.insert(value, record);
    }
    list_variants(&mut records);

    records.into_values().collect()
}

/// The name each variant of a family goes by, and its class value.
type Variants = Vec<(Vec<u8>, Vec<u8>)>;

/// Gives the record of each family the variants that name it, and writes one for a family named with type arguments,
/// as `Shape<Any?>`, from its definition's. A generic class goes by its name alone, not by that of an instance.
fn list_variants(records: &mut BTreeMap<Vec<u8>, mir::Facts>) {
    let mut families: BTreeMap<Vec<u8>, Variants> = BTreeMap::new();
    for record in records.values().filter(|record| !record.value.contains(&b'<')) {
        if let (Some(family), Some(tag)) = (&record.family, &record.tag) {
            families.entry(family.clone()).or_default().push((tag.clone(), record.value.clone()));
        }
    }
    for (family, mut variants) in families {
        variants.sort();
        if let Some(record) = records.get_mut(&family) {
            record.variants = variants;
            continue;
        }
        let definition = family.split(|&byte| byte == b'<').next().unwrap_or_default();
        if let Some(mut record) = records.get(definition).cloned() {
            record.value.clone_from(&family);
            record.variants = variants;
            records.insert(family, record);
        }
    }
}

/// The type an enum's cases, or a struct, are backed by.
fn backing(template: &Declared) -> Option<Vec<u8>> {
    if template.kind != Kind::Enum {
        return template.wraps.clone();
    }
    match template.cases.first()?.1.as_ref()? {
        mir::CaseValue::Int(_) => Some(b"int".to_vec()),
        mir::CaseValue::Text(_) => Some(b"string".to_vec()),
    }
}

/// The class `instance` extends: the enum of a case that carries data, or the class its declaration names.
fn base_of(templates: &Declarations, instance: &Instance) -> Option<Instance> {
    enum_of(templates, instance).or_else(|| {
        let base = templates.get(&instance.class)?.base.clone()?;

        Some(Instance { class: base, arguments: Vec::new() })
    })
}

/// The text of the family `family` as the class `template` extends or implements it where each of its type parameters
/// is `Any?`, which is what `withTag` of that family gives the class for.
fn extended(
    templates: &Declarations,
    interfaces: &Declarations,
    template: &Declared,
    family: &[u8],
) -> Option<Vec<u8>> {
    let arguments = vec![Concrete::Value(Type::Mixed); template.type_parameters.len()];
    let variant = Instance { class: template.key.clone(), arguments };
    let mut above = base_of(templates, &variant);
    while let Some(base) = above {
        if base.class == family {
            return type_text(templates, interfaces, &Concrete::Object(base));
        }
        above = base_of(templates, &base);
    }
    let named = listed(templates, interfaces, &variant)
        .into_iter()
        .find(|(_, named)| named.as_ref().is_some_and(|named| named.class == family));

    named.map(|(text, _)| text)
}

/// An interface's text, and the interface, unless PHP declares it.
type Listed = (Vec<u8>, Option<Instance>);

/// The interfaces of `instance`, in the order PHP's engine lists them: those of the class it extends, those it names
/// and those of its kind, and then those each of these extends, the last one first.
fn listed(templates: &Declarations, interfaces: &Declarations, instance: &Instance) -> Vec<Listed> {
    let Some(template) = templates.get(&instance.class).or_else(|| interfaces.get(&instance.class)) else {
        return Vec::new();
    };
    let mut found = base_of(templates, instance).map_or_else(Vec::new, |base| listed(templates, interfaces, &base));
    let inherited = found.len();
    // A generic class's definition gives each of its type parameters itself.
    let arguments = if instance.arguments.is_empty() {
        let parameters = parameters(templates, interfaces, template);
        bound(&template.type_parameters, &parameters)
    } else {
        bound(&template.type_parameters, &instance.arguments)
    };
    let named = arguments.map_or_else(Vec::new, |arguments| closure(interfaces, &template.implements, &arguments));
    let named = named.into_iter().take(template.implements.len()).filter_map(|named| {
        interfaces.get(&named.class)?;
        let text = type_text(templates, interfaces, &Concrete::Object(named.clone()))?;

        Some((text, Some(named)))
    });
    let kind: &[&[u8]] = match template.kind {
        Kind::Struct => &[b"Sharp\\Struct"],
        Kind::Union if enum_of(templates, instance).is_some() => &[b"Sharp\\Struct"],
        Kind::Enum if backing(template).is_some() => &[b"UnitEnum", b"BackedEnum"],
        Kind::Enum => &[b"UnitEnum"],
        Kind::Class | Kind::Union => &[],
    };
    let own: Vec<Listed> = named.chain(kind.iter().map(|kind| (kind.to_vec(), None))).collect();
    for interface in own {
        add(&mut found, interface);
    }
    let mut next = inherited;
    while let Some((_, interface)) = found.get(next).cloned() {
        if let Some(interface) = interface {
            for extended in listed(templates, interfaces, &interface).into_iter().rev() {
                add(&mut found, extended);
            }
        }
        next += 1;
    }

    found
}

/// Whether the facts hold each type argument the declaration gives an interface, as PHP's engine names it.
fn gives_each_argument(declared: &Declared) -> bool {
    let nullable =
        |written: &Written| matches!(written, Written::Nullable(held) if matches!(**held, Written::Parameter(_)));
    let given = declared.implements.iter().flat_map(|(_, written)| written);

    declared.type_parameters.is_empty()
        || (declared.bounds.iter().all(Option::is_some) && !given.into_iter().any(nullable))
}

/// Each type parameter of the definition as the type a class value names it: its name, a colon and its bound.
fn parameters(templates: &Declarations, interfaces: &Declarations, template: &Declared) -> Vec<Concrete> {
    template
        .type_parameters
        .iter()
        .zip(&template.bounds)
        .filter_map(|(name, bound)| {
            let bound = match bound.as_ref()?.with(&[])? {
                // A parameter with no bound takes every value, `null` too.
                Concrete::Value(Type::Mixed) => b"Any?".to_vec(),
                bound => type_text(templates, interfaces, &bound)?,
            };
            let class = [name.as_slice(), b" : ", &bound].concat();

            Some(Concrete::Object(Instance { class, arguments: Vec::new() }))
        })
        .collect()
}

/// Adds the interface, unless it is listed already.
fn add(found: &mut Vec<Listed>, interface: Listed) {
    if !found.iter().any(|(held, _)| *held == interface.0) {
        found.push(interface);
    }
}
