//! What each class's declaration states, which the members of `ClassMembers` read of a class value, spec section 25:
//! one record for each class value, written into the program as constant data.

use std::collections::BTreeMap;

use mago_syntax::cst::Expression;

use super::Body;
use super::Concrete;
use super::Declared;
use super::Front;
use super::Instance;
use super::Kind;
use super::Unsupported;
use super::bound;
use super::closure;
use super::enum_of;
use super::type_of::Declarations;
use super::type_of::type_text;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

const ABSTRACT: u64 = 1;
const INTERFACE: u64 = 2;
const STRUCT: u64 = 4;
const ENUM: u64 = 8;
const GENERIC: u64 = 16;

impl<'program> Front<'_, 'program> {
    /// The call of the member `name` of `ClassMembers` on the class value `object` holds, when it reads a fact of the
    /// class's record.
    pub(super) fn class_fact(
        &self,
        body: &mut Body<'_>,
        name: &[u8],
        object: &Expression<'program>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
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
            b"enumBackingType" => ("sharp_class_backing", Type::Text.maybe(), None),
            b"genericDefinition" => ("sharp_class_definition", Type::Text.maybe(), None),
            b"interfaces" => ("sharp_class_interfaces", Type::List(Element::Counted), None),
            _ => return Ok(None),
        };
        let mut arguments = vec![mir::Expression::Facts, self.expression(body, object)?];
        arguments.extend(flag.map(|flag| mir::Expression::Int(flag.cast_signed())));

        Ok(Some(mir::Expression::Runtime(symbol, returns, arguments)))
    }
}

/// The record of each class value of `made`, and of each interface, in the order of their texts.
pub(super) fn records<'instance>(
    templates: &Declarations,
    interfaces: &Declarations,
    made: impl Iterator<Item = &'instance Instance>,
) -> Vec<mir::Facts> {
    // A class value can name an interface, or a generic class's definition, which no object is made of.
    let definitions = templates.iter().filter(|(_, template)| !template.type_parameters.is_empty());
    let declared: Vec<Instance> = interfaces
        .keys()
        .chain(definitions.map(|(key, _)| key))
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
        let case = enum_of(templates, &instance).is_some();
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
        let record = mir::Facts { value: value.clone(), flags, base, backing: backing(template), interfaces: listed };
        records.insert(value, record);
    }

    records.into_values().collect()
}

/// The type an enum's cases are backed by.
fn backing(template: &Declared) -> Option<Vec<u8>> {
    if template.kind != Kind::Enum {
        return None;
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
    let arguments = bound(&template.type_parameters, &instance.arguments);
    let is_bound = arguments.is_some();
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
    // A definition gives its interfaces its own type parameters, which equal no type the code names.
    let open = template.implements.iter().filter(|_| !template.type_parameters.is_empty() && !is_bound);
    let open = open.filter_map(|(class, written)| {
        interfaces.get(class)?;
        let named = Instance { class: class.clone(), arguments: Vec::new() };
        let mut text = type_text(templates, interfaces, &Concrete::Object(named.clone()))?;
        if !written.is_empty() {
            text.extend_from_slice(b"<?>");
        }

        Some((text, Some(named)))
    });
    let own: Vec<Listed> = named.chain(open).chain(kind.iter().map(|kind| (kind.to_vec(), None))).collect();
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

/// Adds the interface, unless it is listed already.
fn add(found: &mut Vec<Listed>, interface: Listed) {
    if !found.iter().any(|(held, _)| *held == interface.0) {
        found.push(interface);
    }
}
