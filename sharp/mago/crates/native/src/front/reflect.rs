//! `Class<T>.constructor()`: the `Constructor` of the class a class value names, with each `Parameter` it takes.

use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::Expression;
use mago_word::word;

use super::Body;
use super::CONSTRUCTOR;
use super::Concrete;
use super::Fallback;
use super::Front;
use super::Instance;
use super::Item;
use super::Unsupported;
use super::Written;
use super::any::any_shape;
use super::bound;
use super::is_static;
use super::type_of::type_text;
use super::variable_name;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

/// What a `Constructor` says of the constructor a class declares.
#[derive(Debug, Clone)]
pub(super) struct Reflected {
    /// The class that declares it.
    declaring: Vec<u8>,
    /// The name of its case of `Visibility`.
    visibility: &'static [u8],
    parameters: Vec<Taken>,
}

#[derive(Debug, Clone)]
struct Taken {
    name: Vec<u8>,
    /// The type the parameter is written with, which a variadic one gives each of its values.
    written: Written,
    variadic: bool,
    default: Option<Fallback>,
}

impl<'program> Front<'program, '_> {
    /// What `constructor()` gives of the constructor `class` declares, or none where it declares none.
    pub(super) fn reflected(
        &self,
        class: Item<'program>,
        type_parameters: &[Vec<u8>],
    ) -> Result<Option<Reflected>, Unsupported> {
        let declared = class.members.iter().find_map(|member| match member {
            ClassLikeMember::Method(method) if method.name.value == class.name.value && !is_static(method) => {
                Some(method)
            }
            _ => None,
        });
        let Some(method) = declared else {
            return Ok(None);
        };
        let name = self.codebase.class_key(word(self.checked.names().get(class.name)));
        let (Some(metadata), Some(owner)) =
            (self.codebase.get_method(name, word(CONSTRUCTOR)), self.codebase.get_class_like(name))
        else {
            return Ok(None);
        };
        let Some(member) = &metadata.method_metadata else {
            return Ok(None);
        };
        // A member is no wider than its class.
        let visibility: &[u8] = if member.visibility.is_private() {
            b"Private"
        } else if member.visibility.is_protected() {
            b"Protected"
        } else if metadata.flags.is_internal_reach() || owner.flags.is_internal_reach() {
            b"Internal"
        } else {
            b"Public"
        };
        let mut defaults = self.optional(method)?.into_iter();
        let mut parameters = Vec::new();
        for parameter in &method.parameter_list.parameters {
            if self.is_console(parameter) {
                return Ok(None);
            }
            let Some(hint) = &parameter.hint else {
                return Ok(None);
            };
            parameters.push(Taken {
                name: variable_name(parameter.variable.name),
                written: self.written(hint, type_parameters)?,
                variadic: parameter.ellipsis.is_some(),
                default: if parameter.default_value.is_some() { defaults.next() } else { None },
            });
        }

        Ok(Some(Reflected { declaring: self.key(class), visibility, parameters }))
    }

    /// The default of the parameter at `position` of the constructor the class `declaring` declares, as
    /// `Parameter.defaultValue()` gives it. Each default the compiler takes runs no code.
    pub(super) fn default_value(
        &self,
        body: &mut Body<'_>,
        declaring: &Expression<'program>,
        position: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let tables = body.tables;
        let class = self.expression(body, declaring)?;
        let index = self.expression(body, position)?;
        let held = body.temporary(Type::Text);
        let at = body.temporary(Type::Int);
        // A default is read of a `Parameter`, so what no class below matches is a parameter with none.
        let missing = |name: &[u8]| {
            let message = [
                b"`defaultValue` reads a parameter that has a default, and `".as_slice(),
                name,
                b"` of `__construct` has none.",
            ]
            .concat();
            let message = Box::new(mir::Expression::Text(message));
            let error = mir::Expression::Exception(mir::Exception::ArgumentOutOfRange, message);

            mir::Expression::Throw(Box::new(self.at(declaring, error)), Type::Mixed)
        };
        let mut found = missing(b"");
        for (key, template) in &tables.templates {
            let Some(reflected) = template.reflected.as_ref().filter(|reflected| reflected.declaring == *key) else {
                continue;
            };
            let class = Concrete::Object(Instance { class: key.clone(), arguments: Vec::new() });
            let Some(text) = type_text(&tables.templates, &tables.interfaces, &class) else {
                continue;
            };
            for (taken, position) in reflected.parameters.iter().zip(0..) {
                let value = match &taken.default {
                    Some(default) => boxed_default(default),
                    None => Some(missing(&taken.name)),
                };
                let Some(value) = value else {
                    return self.refuse(declaring, "This default value as an `Any`");
                };
                let named = mir::Expression::Text(text.clone());
                let same_class = mir::Expression::Binary(
                    mir::Binary::Equal,
                    Type::Text,
                    Box::new(mir::Expression::Local(held)),
                    Box::new(named),
                );
                let same_position = mir::Expression::Binary(
                    mir::Binary::Equal,
                    Type::Int,
                    Box::new(mir::Expression::Local(at)),
                    Box::new(mir::Expression::Int(position)),
                );
                let both = mir::Expression::And(Box::new(same_class), Box::new(same_position));
                found = mir::Expression::Conditional(Box::new(both), Box::new(value), Box::new(found));
            }
        }
        let read = mir::Expression::Then(Box::new(mir::Expression::Assign(at, Box::new(index))), Box::new(found));

        Ok(mir::Expression::Then(Box::new(mir::Expression::Assign(held, Box::new(class))), Box::new(read)))
    }

    /// The `Constructor` of the class the value of `object` names, or null for a class with none. The classes it can
    /// name are those the program makes, and each class it declares.
    pub(super) fn constructor_of(
        &self,
        body: &mut Body<'_>,
        object: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let tables = body.tables;
        let library = |name: &[u8]| Instance { class: name.to_vec(), arguments: Vec::new() };
        let made = |name: &[u8]| {
            let instance = library(name);
            let info = self.info(tables, &instance)?;
            let build = self.method_of(tables, &instance, CONSTRUCTOR, Vec::new())?;

            Some((info.id, build.id))
        };
        let visibility = self.info(tables, &library(b"sharp\\visibility"));
        let (Some(constructor), Some(parameter), Some(visibility)) =
            (made(b"sharp\\constructor"), made(b"sharp\\parameter"), visibility)
        else {
            return self.refuse(object, "`constructor()` without the classes it gives");
        };
        let value = self.expression(body, object)?;
        let held = body.temporary(Type::Text);
        let declared = tables.templates.keys().map(|key| library(key));
        let mut instances: Vec<Instance> = tables.classes.keys().cloned().chain(declared).collect();
        instances.sort();
        instances.dedup();
        let mut found = mir::Expression::Null(Type::Object);
        for instance in instances {
            let Some(template) = tables.templates.get(&instance.class) else {
                continue;
            };
            // A class with no constructor gives the null the others fall to. One the compiler gives a class takes
            // nothing, and an event's takes its parameters.
            let written = template.methods.iter().find(|method| method.name == CONSTRUCTOR);
            let takes_its_own = template.constructs || template.reflected.is_some();
            if written.is_none_or(|method| !takes_its_own && method.parameters.is_empty()) {
                continue;
            }
            let class = Concrete::Object(instance.clone());
            let Some(text) = type_text(&tables.templates, &tables.interfaces, &class) else {
                continue;
            };
            let described = template.reflected.as_ref().and_then(|reflected| {
                let arguments = bound(&template.type_parameters, &instance.arguments)?;
                let declaring = Concrete::Object(library(&reflected.declaring));
                let declaring = type_text(&tables.templates, &tables.interfaces, &declaring)?;
                let cases = &tables.templates.get(b"sharp\\visibility".as_slice())?.cases;
                let case = cases.iter().position(|(name, _)| name == reflected.visibility)?;
                let parameters = reflected.parameters.iter().zip(0..).map(|(taken, position)| {
                    let kind = taken.written.with(&arguments)?;
                    let kind = type_text(&tables.templates, &tables.interfaces, &kind)?;
                    let values = vec![
                        mir::Expression::Text(declaring.clone()),
                        mir::Expression::Text(CONSTRUCTOR.to_vec()),
                        mir::Expression::Int(position),
                        mir::Expression::Text(taken.name.clone()),
                        mir::Expression::Text(kind),
                        mir::Expression::Bool(taken.variadic || taken.default.is_some()),
                        mir::Expression::Bool(taken.variadic),
                        mir::Expression::Bool(taken.default.is_some()),
                    ];

                    Some(mir::Expression::New(parameter.0, parameter.1, values))
                });
                let parameters = parameters.collect::<Option<Vec<_>>>()?;
                let values = vec![
                    mir::Expression::Text(declaring),
                    mir::Expression::Case(visibility.id, case),
                    mir::Expression::List(Element::Counted, parameters),
                ];

                Some(mir::Expression::New(constructor.0, constructor.1, values))
            });
            // A generic class's definition, and a constructor the program's code does not write, are not read yet.
            let described = described.unwrap_or_else(|| {
                let message = [b"`constructor()` of ".as_slice(), &text, b" is not compiled yet."].concat();
                let message = Box::new(mir::Expression::Text(message));
                let error = mir::Expression::Exception(mir::Exception::Error, message);

                mir::Expression::Throw(Box::new(self.at(object, error)), Type::Object)
            });
            let named = Box::new(mir::Expression::Text(text));
            let matches_it =
                mir::Expression::Binary(mir::Binary::Equal, Type::Text, Box::new(mir::Expression::Local(held)), named);
            found = mir::Expression::Conditional(Box::new(matches_it), Box::new(described), Box::new(found));
        }
        let read = mir::Expression::Assign(held, Box::new(value));

        Ok(mir::Expression::Then(Box::new(read), Box::new(found)))
    }
}

fn boxed_default(default: &Fallback) -> Option<mir::Expression> {
    let (kind, value) = match default {
        Fallback::Null => return Some(mir::Expression::Null(Type::Mixed)),
        Fallback::Bool(value) => (Type::Bool, mir::Expression::Bool(*value)),
        Fallback::Int(value) => (Type::Int, mir::Expression::Int(*value)),
        Fallback::Float(value) => (Type::Float, mir::Expression::Float(*value)),
        Fallback::Text(value) => (Type::Text, mir::Expression::Text(value.clone())),
        // A collection goes in as the array PHP reads it as.
        Fallback::EmptyList => {
            let shape = any_shape(&Concrete::List(Box::new(Concrete::Value(Type::Mixed))))?;
            let empty = mir::Expression::List(Element::Mixed, Vec::new());

            return Some(mir::Expression::Collected(shape, Box::new(empty)));
        }
    };

    Some(mir::Expression::Boxed(kind, Box::new(value)))
}
