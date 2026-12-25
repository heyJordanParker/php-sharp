//! `Class<T>.properties()` and `fields()`: a `Property` or a `Field` of each member the class of a class value
//! declares, its own first and then those it inherits, in the order they are declared, spec section 25.

use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::ModifierSequenceExt;
use mago_syntax::cst::Property;
use mago_syntax::cst::PropertyHook;
use mago_syntax::cst::PropertyHookBody;
use mago_syntax::cst::PropertyHookList;
use mago_syntax::cst::Sequence;
use mago_word::word;

use super::Body;
use super::CONSTRUCTOR;
use super::Concrete;
use super::Front;
use super::Instance;
use super::Item;
use super::Tables;
use super::Unsupported;
use super::Written;
use super::bound;
use super::reflect::by_text;
use super::type_of::type_text;
use super::variable_name;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

const PROPERTIES: &str = "properties";
const FIELDS: &str = "fields";
const PROPERTY: &str = "property";
const FIELD: &str = "field";
const PROPERTY_TYPE: &str = "propertyType";

/// A property or a field a class declares.
#[derive(Debug, Clone)]
pub(super) struct Member {
    name: Vec<u8>,
    /// The name of its case of `Visibility`.
    visibility: &'static [u8],
    /// The name of the case of `Visibility` that reaches its `set` or `init`, none for a get-only one.
    writer: Option<&'static [u8]>,
    is_init: bool,
    is_static: bool,
    is_extern: bool,
    is_virtual: bool,
    is_abstract: bool,
    is_override: bool,
    is_field: bool,
    /// Whether it is storage a `Field` reads.
    stored: bool,
    /// The text of the class value of its type, where its type names no type parameter.
    spelled: Option<Vec<u8>>,
    /// The type it is written with, none for one that is not compiled.
    written: Option<Written>,
}

/// What a declaration writes of one member.
struct Declaration<'declaration, 'arena> {
    name: Vec<u8>,
    modifiers: &'declaration Sequence<'arena, Modifier<'arena>>,
    hint: Option<&'declaration Hint<'arena>>,
    is_field: bool,
    runs_accessor: bool,
}

/// The members a class value's class holds, each with the class that declares it, and the type arguments their types
/// read.
type Listed<'tables> = (Vec<(&'tables [u8], &'tables Member)>, Vec<(Vec<u8>, Concrete)>);

impl<'program> Front<'program, '_> {
    /// The properties and fields `class` declares, in the order it declares them.
    pub(super) fn declared_members(&self, class: Item<'program>, type_parameters: &[Vec<u8>]) -> Vec<Member> {
        let mut members = Vec::new();
        for member in class.members {
            match member {
                ClassLikeMember::Property(Property::Plain(plain)) => {
                    for item in &plain.items {
                        let declared = Declaration {
                            name: variable_name(item.variable().name),
                            modifiers: &plain.modifiers,
                            hint: plain.hint.as_ref(),
                            is_field: true,
                            runs_accessor: false,
                        };
                        members.extend(self.declared_member(class, type_parameters, declared));
                    }
                }
                ClassLikeMember::Property(Property::Hooked(hooked)) => {
                    let declared = Declaration {
                        name: variable_name(hooked.item.variable().name),
                        modifiers: &hooked.modifiers,
                        hint: hooked.hint.as_ref(),
                        is_field: false,
                        runs_accessor: runs_accessor(&hooked.hook_list),
                    };
                    members.extend(self.declared_member(class, type_parameters, declared));
                }
                ClassLikeMember::Property(Property::Computed(computed)) => {
                    let declared = Declaration {
                        name: variable_name(computed.variable.name),
                        modifiers: &computed.modifiers,
                        hint: computed.hint.as_ref(),
                        is_field: false,
                        runs_accessor: true,
                    };
                    members.extend(self.declared_member(class, type_parameters, declared));
                }
                ClassLikeMember::Method(method) if method.name.value == class.name.value => {
                    for parameter in &method.parameter_list.parameters {
                        if !parameter.is_promoted_property() {
                            continue;
                        }
                        let declared = Declaration {
                            name: variable_name(parameter.variable.name),
                            modifiers: &parameter.modifiers,
                            hint: parameter.hint.as_ref(),
                            is_field: parameter.hooks.is_none(),
                            runs_accessor: parameter.hooks.as_ref().is_some_and(runs_accessor),
                        };
                        members.extend(self.declared_member(class, type_parameters, declared));
                    }
                }
                _ => {}
            }
        }

        members
    }

    /// What reflection reads of the member `declared`, or none for one the checker keeps no property for.
    fn declared_member(
        &self,
        class: Item<'program>,
        type_parameters: &[Vec<u8>],
        declared: Declaration<'_, '_>,
    ) -> Option<Member> {
        let key = self.codebase.class_key(word(self.checked.names().get(class.name)));
        let owner = self.codebase.get_class_like(key)?;
        let property = owner.properties.get(&word([b"$".as_slice(), &declared.name].concat()))?;
        let visibility: &[u8] = if property.read_visibility.is_private() {
            b"Private"
        } else if property.read_visibility.is_protected() {
            b"Protected"
        } else if property.flags.is_internal_reach() || owner.flags.is_internal_reach() {
            b"Internal"
        } else {
            b"Public"
        };
        let get_only = property.flags.is_readonly()
            || (property.flags.is_virtual_property() && !property.hooks.contains_key(&word("set")));
        let is_init = property.flags.is_init();
        let writer: Option<&[u8]> = if get_only && !is_init {
            None
        } else if property.flags.is_internal_set()
            || (property.flags.is_internal_reach() && property.write_visibility == property.read_visibility)
        {
            Some(b"Internal")
        } else if property.write_visibility.is_private() {
            Some(b"Private")
        } else if property.write_visibility.is_protected() {
            Some(b"Protected")
        } else {
            Some(b"Public")
        };
        let sealed = self.codebase.is_enum_or_final_class(key);
        let is_virtual = !sealed && !property.flags.is_final() && !property.read_visibility.is_private();
        let is_abstract = declared.modifiers.contains_abstract();
        let is_extern = declared.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Extern(_)));
        let is_field = declared.is_field;
        let is_static = declared.modifiers.contains_static();
        let is_override = declared.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Override(_)));
        let stored = is_field || (!is_extern && !declared.runs_accessor && !is_abstract && !is_virtual);
        let written = declared.hint.and_then(|hint| self.written(hint, type_parameters).ok());
        let spelled = declared.hint.and_then(|hint| self.hint_text(hint));

        Some(Member {
            name: declared.name,
            visibility,
            writer,
            is_init,
            is_static,
            is_extern,
            is_virtual,
            is_abstract,
            is_override,
            is_field,
            stored,
            spelled,
            written,
        })
    }

    /// The members of the class the value of `object` names that `what` lists, `properties` or `fields`, or for
    /// `property` or `field` the one `name` gives the name of, or null.
    pub(super) fn member_list(
        &self,
        body: &mut Body<'_>,
        what: &[u8],
        object: &Expression<'program>,
        name: Option<&Expression<'program>>,
    ) -> Result<mir::Expression, Unsupported> {
        let what = match what {
            b"fields" => FIELDS,
            b"field" => FIELD,
            b"property" => PROPERTY,
            _ => PROPERTIES,
        };
        let mut arguments = vec![self.expression(body, object)?];
        if let Some(name) = name {
            arguments.push(self.expression(body, name)?);
        }
        let function = match body.tables.reflection(what) {
            Some(function) => function,
            None => self.member_list_function(body.tables, what, object)?,
        };

        Ok(mir::Expression::Call(function, arguments))
    }

    /// What `Internal.propertyType` gives: the class value of the type of the property `name` of the class value
    /// `read_on`.
    pub(super) fn property_type(
        &self,
        body: &mut Body<'_>,
        read_on: &Expression<'program>,
        name: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let class = self.expression(body, read_on)?;
        let property = self.expression(body, name)?;
        let function = match body.tables.reflection(PROPERTY_TYPE) {
            Some(function) => function,
            None => property_type_function(body.tables),
        };

        Ok(mir::Expression::Call(function, vec![class, property]))
    }

    fn member_list_function(
        &self,
        tables: &Tables,
        what: &'static str,
        object: &Expression<'program>,
    ) -> Result<mir::FunctionId, Unsupported> {
        let library = |name: &[u8]| Instance { class: name.to_vec(), arguments: Vec::new() };
        let fields = what == FIELDS || what == FIELD;
        let single = what == PROPERTY || what == FIELD;
        let gives = if single { Type::Object } else { Type::List(Element::Counted) };
        let empty = || {
            if single {
                mir::Expression::Null(Type::Object)
            } else {
                mir::Expression::List(Element::Counted, Vec::new())
            }
        };
        let [held, sought] = [0, 1].map(mir::Local);
        let built: &[u8] = if fields { b"sharp\\field" } else { b"sharp\\property" };
        let built = library(built);
        let class = self.info(tables, &built);
        let constructor = self.method_of(tables, &built, CONSTRUCTOR, Vec::new());
        let visibility = self.info(tables, &library(b"sharp\\visibility"));
        let cases = tables.templates.get(b"sharp\\visibility".as_slice()).map(|template| &template.cases);
        let found = (class, constructor, visibility, cases);
        let (Some(class), Some(constructor), Some(visibility), Some(cases)) = found else {
            return self.refuse(object, "`properties()` or `fields()` without the classes they give");
        };
        let case = |name: &[u8]| {
            let index = cases.iter().position(|(held, _)| held == name)?;

            Some(mir::Expression::Case(visibility.id, index))
        };
        let mut arms = Vec::new();
        for (instance, text) in classes(tables) {
            let none = || {
                let message = format!("`{what}()` of this class is not compiled yet.");

                thrown(&message, gives)
            };
            let Some((members, arguments)) = listed(tables, &instance) else {
                arms.push((text, none()));
                continue;
            };
            let wanted =
                members.into_iter().filter(|(_, member)| if fields { member.stored } else { !member.is_field });
            let described = wanted.map(|(declaring, member)| {
                let declaring = Concrete::Object(library(declaring));
                let declaring = type_text(&tables.templates, &tables.interfaces, &declaring)?;
                let mut values = Vec::new();
                if !fields {
                    values.push(mir::Expression::Text(text.clone()));
                }
                values.push(mir::Expression::Text(declaring));
                values.push(mir::Expression::Text(member.name.clone()));
                values.push(case(member.visibility)?);
                if fields {
                    let kind = member_type(tables, member, &arguments)?;
                    values.push(mir::Expression::Text(kind));
                    values.push(mir::Expression::Bool(member.is_static));
                } else {
                    values.push(match member.writer {
                        Some(writer) => case(writer)?,
                        None => mir::Expression::Null(Type::Object),
                    });
                    let facts = [
                        member.is_init,
                        member.is_static,
                        member.is_extern,
                        member.is_virtual,
                        member.is_abstract,
                        member.is_override,
                    ];
                    values.extend(facts.map(mir::Expression::Bool));
                }

                Some((member.name.clone(), mir::Expression::New(class.id, constructor.id, values)))
            });
            let described = described.collect::<Option<Vec<_>>>().map(|named| {
                if single {
                    return by_text(named, sought, &empty());
                }

                mir::Expression::List(Element::Counted, named.into_iter().map(|(_, value)| value).collect())
            });
            arms.push((text, described.unwrap_or_else(none)));
        }
        let found = by_text(arms, held, &empty());
        let locals = vec![Type::Text; if single { 2 } else { 1 }];

        Ok(tables.reflecting(what, locals.len(), locals, gives, found))
    }
}

/// The function that gives the class value of the type of a property by the class value it is read on and its name.
fn property_type_function(tables: &Tables) -> mir::FunctionId {
    let [held, name] = [0, 1].map(mir::Local);
    let unread = || thrown("The type of this property is not compiled yet.", Type::Text);
    let mut arms = Vec::new();
    for (instance, text) in classes(tables) {
        let Some((members, arguments)) = listed(tables, &instance) else {
            continue;
        };
        let types = members.into_iter().filter(|(_, member)| !member.is_field).map(|(_, member)| {
            let kind = member_type(tables, member, &arguments);

            (member.name.clone(), kind.map_or_else(unread, mir::Expression::Text))
        });
        arms.push((text, by_text(types.collect(), name, &unread())));
    }
    let found = by_text(arms, held, &unread());

    tables.reflecting(PROPERTY_TYPE, 2, vec![Type::Text, Type::Text], Type::Text, found)
}

/// The text of the class value of the type of `member`, with `arguments` for its class's type parameters.
fn member_type(tables: &Tables, member: &Member, arguments: &[(Vec<u8>, Concrete)]) -> Option<Vec<u8>> {
    let read = || declared_text(tables, &member.written.as_ref()?.with(arguments)?);

    member.spelled.clone().or_else(read)
}

/// The text of the class value of a type that names a type parameter, or none for one that holds a value of any type,
/// which may stand for a union that the compiler does not keep.
pub(super) fn declared_text(tables: &Tables, kind: &Concrete) -> Option<Vec<u8>> {
    let text = type_text(&tables.templates, &tables.interfaces, kind)?;
    let any = text.split(|byte| !byte.is_ascii_alphanumeric() && *byte != b'\\').any(|word| word == b"Any");

    (!any).then_some(text)
}

/// Each class of the program a class value can name, with the text its class value holds.
pub(super) fn classes(tables: &Tables) -> Vec<(Instance, Vec<u8>)> {
    let plain = |key: &Vec<u8>| Instance { class: key.clone(), arguments: Vec::new() };
    let declared = tables.templates.keys().chain(tables.interfaces.keys()).map(plain);
    let mut instances: Vec<Instance> = tables.classes.keys().cloned().chain(declared).collect();
    instances.sort();
    instances.dedup();

    let named = instances.into_iter().filter_map(|instance| {
        let class = Concrete::Object(instance.clone());
        let text = type_text(&tables.templates, &tables.interfaces, &class)?;

        Some((instance, text))
    });

    named.collect()
}

/// The members of the class of `instance`, its own first and then those it inherits, or none for a class whose members
/// are not compiled yet: an interface's, and those of a generic class named without its arguments.
fn listed<'tables>(tables: &'tables Tables, instance: &Instance) -> Option<Listed<'tables>> {
    let template = tables.templates.get(&instance.class)?;
    let arguments = bound(&template.type_parameters, &instance.arguments)?;
    let mut members: Vec<(&[u8], &Member)> = Vec::new();
    let mut class = template;
    loop {
        for member in &class.members {
            if !members.iter().any(|(_, held)| held.name == member.name) {
                members.push((class.key.as_slice(), member));
            }
        }
        let Some(base) = &class.base else {
            break;
        };
        class = tables.templates.get(base)?;
        // What a generic base's members read is not compiled yet.
        if !class.type_parameters.is_empty() {
            return None;
        }
    }
    // PHP declares no property of an `extern` one's name, so it follows the others.
    members.sort_by_key(|(_, member)| member.is_extern);

    Some((members, arguments))
}

fn runs_accessor(hooks: &PropertyHookList<'_>) -> bool {
    let runs = |hook: &PropertyHook<'_>| matches!(hook.body, PropertyHookBody::Concrete(_));

    hooks.hooks.iter().any(runs)
}

pub(super) fn thrown(message: &str, gives: Type) -> mir::Expression {
    let message = Box::new(mir::Expression::Text(message.as_bytes().to_vec()));
    let error = mir::Expression::Exception(mir::Exception::Error, message);

    mir::Expression::Throw(Box::new(error), gives)
}
