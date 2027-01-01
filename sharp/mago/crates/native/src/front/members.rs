//! `Class<T>.properties()` and `fields()`: a `Property` or a `Field` of each member the class of a class value
//! declares, its own first and then those it inherits, in the order they are declared, spec section 25.

use mago_hash::HashMap;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArrayAccess;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::ModifierSequenceExt;
use mago_syntax::cst::Property;
use mago_syntax::cst::PropertyHook;
use mago_syntax::cst::PropertyHookBody;
use mago_syntax::cst::PropertyHookList;
use mago_syntax::cst::PropertyItem;
use mago_syntax::cst::Sequence;
use mago_word::word;

use super::Body;
use super::CONSTRUCTOR;
use super::ClassInfo;
use super::Concrete;
use super::Declared;
use super::Fallback;
use super::Front;
use super::Instance;
use super::Item;
use super::SELF;
use super::Tables;
use super::Unsupported;
use super::Written;
use super::bound;
use super::facts::parameters;
use super::names_self;
use super::reflect::boxed_default;
use super::reflect::by_text;
use super::type_of::type_text;
use super::variable_name;
use crate::fixed::FixedBytes;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

const PROPERTIES: &str = "properties";
const FIELDS: &str = "fields";
const PROPERTY: &str = "property";
const FIELD: &str = "field";
const PROPERTY_TYPE: &str = "propertyType";
const ACCESSORS: &str = "accessors";
const INITIALIZED: &str = "isInitialized";

/// A property or a field a class declares.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "llvm", derive(serde::Serialize, serde::Deserialize))]
pub(super) struct Member {
    pub(super) name: Vec<u8>,
    /// The name of its case of `Visibility`.
    #[cfg_attr(feature = "llvm", serde(with = "crate::fixed::bytes"))]
    pub(super) visibility: FixedBytes,
    /// The name of the case of `Visibility` that reaches its `set` or `init`, none for a get-only one.
    #[cfg_attr(feature = "llvm", serde(with = "crate::fixed::maybe"))]
    pub(super) writer: Option<FixedBytes>,
    pub(super) is_init: bool,
    pub(super) is_static: bool,
    is_extern: bool,
    is_virtual: bool,
    is_abstract: bool,
    is_override: bool,
    pub(super) is_field: bool,
    /// Whether it keeps a value of its own.
    has_storage: bool,
    /// Whether it is storage a `Field` reads.
    pub(super) stored: bool,
    /// The text of the class value of its type, where its type names no type parameter.
    spelled: Option<Vec<u8>>,
    /// The name of each element of its tuple type, empty for a type with no named element.
    names: Vec<Option<Vec<u8>>>,
    /// The type it is written with, none for one that is not compiled.
    pub(super) written: Option<Written>,
    /// Its type where it names `Self`, which reflection reads as the class it reads the member of.
    own: Option<Written>,
    /// Whether it runs a `get` and a `set`, none for one whose accessors are not compiled yet.
    pub(super) accessors: Option<[bool; 2]>,
    /// The initial value it declares, when it declares one: `None` for one that runs code.
    pub(super) initial: Option<Option<Fallback>>,
}

impl Member {
    /// The text of the type as PHP# writes it, where its type names no type parameter.
    pub(super) fn spelled(&self) -> Option<&[u8]> {
        self.spelled.as_deref()
    }

    /// Whether its initial value is no written one, so a function of its class gives it.
    pub(super) fn runs_initial(&self) -> bool {
        self.initial.as_ref().is_some_and(|initial| initial.as_ref().and_then(boxed_default).is_none())
    }
}

/// The initial value `class` declares for its member `name`.
fn initial_of<'program>(class: Item<'program>, name: &[u8]) -> Option<&'program Expression<'program>> {
    class.members.iter().find_map(|member| match member {
        ClassLikeMember::Property(Property::Plain(plain)) => plain.items.iter().find_map(|item| match item {
            PropertyItem::Concrete(item) if variable_name(item.variable.name) == name => Some(item.value),
            _ => None,
        }),
        ClassLikeMember::Property(Property::Hooked(hooked)) => {
            let initial = hooked.initial_value.as_ref().filter(|_| variable_name(hooked.item.variable().name) == name);

            initial.map(|initial| initial.value)
        }
        _ => None,
    })
}

/// What a declaration writes of one member.
struct Declaration<'declaration, 'arena> {
    name: Vec<u8>,
    modifiers: &'declaration Sequence<'arena, Modifier<'arena>>,
    hint: Option<&'declaration Hint<'arena>>,
    is_field: bool,
    has_storage: bool,
    runs_accessor: bool,
    /// Whether it runs a `get` and a `set`.
    hooks: [bool; 2],
    initial: Option<&'declaration Expression<'arena>>,
}

/// The members a class value's class holds, each with the class that declares it, and the type arguments their types
/// read.
pub(super) type Listed<'tables> = (Vec<(&'tables [u8], &'tables Member)>, Vec<(Vec<u8>, Concrete)>);

impl<'program> Front<'program, '_> {
    /// The function of each initial value of `instance` that runs code, which `defaultValue` calls.
    pub(super) fn initials(
        &self,
        tables: &Tables,
        class: Item<'program>,
        instance: &Instance,
        info: &ClassInfo,
    ) -> Result<Vec<(mir::FunctionId, mir::Function)>, Unsupported> {
        let mut wanted: Vec<(&Vec<u8>, mir::FunctionId)> =
            tables.initials.iter().filter(|((of, _), _)| of == instance).map(|((_, name), &id)| (name, id)).collect();
        wanted.sort_by_key(|(_, id)| id.0);

        let mut functions = Vec::new();
        for (name, id) in wanted {
            let Some(value) = initial_of(class, name) else {
                return self.refuse(class.name, "The default value of this member");
            };
            let mut body = Body {
                awaits: false,
                tables,
                this: None,
                arguments: &info.arguments,
                locals: Vec::new(),
                scopes: vec![HashMap::default()],
                loops: Vec::new(),
                cells: HashMap::default(),
                captured: Vec::new(),
                returns: Some(Type::Mixed),
                yields: None,
                any_items: false,
                copies: Vec::new(),
                field: None,
            };
            let held = info.fields.get(name).or_else(|| info.statics.as_ref()?.fields.get(name));
            let kind = match held {
                Some(&(_, kind)) => kind,
                None => self.type_of(&body, value)?,
            };
            let written = self.expression_as(&mut body, value, Some(kind))?;
            let boxed = self.boxed_as(&body, value, kind, written)?;
            let function = mir::Function {
                name: [class.name.value, b"::", name.as_slice(), b"#initial"].concat(),
                parameters: 0,
                locals: body.locals,
                returns: Some(Type::Mixed),
                asynchronous: false,
                yields: None,
                body: vec![mir::Statement::Return(Some(boxed))],
            };
            functions.push((id, function));
        }

        Ok(functions)
    }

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
                            has_storage: true,
                            runs_accessor: false,
                            hooks: [false; 2],
                            initial: match item {
                                PropertyItem::Concrete(item) => Some(item.value),
                                PropertyItem::Abstract(_) => None,
                            },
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
                        has_storage: self.checked.names().has_storage(&hooked.hook_list),
                        runs_accessor: runs_accessor(&hooked.hook_list),
                        hooks: accessors_run(&hooked.hook_list),
                        initial: hooked.initial_value.as_ref().map(|initial| initial.value),
                    };
                    members.extend(self.declared_member(class, type_parameters, declared));
                }
                ClassLikeMember::Property(Property::Computed(computed)) => {
                    let declared = Declaration {
                        name: variable_name(computed.variable.name),
                        modifiers: &computed.modifiers,
                        hint: computed.hint.as_ref(),
                        is_field: false,
                        has_storage: false,
                        runs_accessor: true,
                        hooks: [true, false],
                        initial: None,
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
                            has_storage: true,
                            runs_accessor: parameter.hooks.as_ref().is_some_and(runs_accessor),
                            hooks: parameter.hooks.as_ref().map_or([false; 2], accessors_run),
                            initial: None,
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
        let own = declared
            .hint
            .filter(|hint| names_self(hint))
            .and_then(|hint| self.written(hint, &[type_parameters, &[SELF.to_vec()]].concat()).ok());
        let spelled = declared.hint.filter(|hint| !names_self(hint)).and_then(|hint| self.hint_text(hint));
        let names = declared.hint.map_or_else(Vec::new, element_names);

        // Which accessors the other kinds run is not followed.
        let accessors = (!is_abstract && !is_extern).then_some(declared.hooks);

        let initial = declared.initial.map(|value| self.written_value(value).ok());

        Some(Member {
            initial,
            accessors,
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
            has_storage: declared.has_storage,
            stored,
            spelled,
            names,
            written,
            own,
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

    /// The class value, the property's name and which of its accessors `Internal.accessors(…)[which]` reads.
    pub(super) fn accessor_read(
        &self,
        access: &'program ArrayAccess<'program>,
    ) -> Option<[&'program Expression<'program>; 3]> {
        let Expression::Call(Call::Method(call)) = access.array.unparenthesized() else {
            return None;
        };
        let ClassLikeMemberSelector::Identifier(name) = &call.method else {
            return None;
        };
        let [Argument::Positional(read_on), Argument::Positional(property)] = call.argument_list.arguments.as_slice()
        else {
            return None;
        };
        let accessors = name.value == b"accessors" && self.names_internal(call.object);

        accessors.then_some([read_on.value, property.value, access.index])
    }

    /// What `Internal.accessors(readOn, name)[which]` gives: the `Method` of the `get` or the `set` the property runs,
    /// or null.
    pub(super) fn accessor_of(
        &self,
        body: &mut Body<'_>,
        read: [&Expression<'program>; 3],
    ) -> Result<mir::Expression, Unsupported> {
        let mut arguments = Vec::new();
        for value in read {
            arguments.push(self.expression(body, value)?);
        }
        let function = match body.tables.reflection(ACCESSORS) {
            Some(function) => function,
            None => self.accessors_function(body.tables, read[0])?,
        };

        Ok(mir::Expression::Call(function, arguments))
    }

    fn accessors_function(
        &self,
        tables: &Tables,
        object: &Expression<'program>,
    ) -> Result<mir::FunctionId, Unsupported> {
        let Some(built) = self.built(tables, b"sharp\\method") else {
            return self.refuse(object, "`getter()` without the classes it gives");
        };
        let [held, name, which] = [0, 1, 2].map(mir::Local);
        let unread = || thrown("The accessors of this property are not compiled yet.", Type::Object);
        let mut arms = Vec::new();
        for (instance, text) in classes(tables) {
            let Some((members, _)) = listed(tables, &instance) else {
                continue;
            };
            let properties = members.into_iter().filter(|(_, member)| !member.is_field).map(|(declaring, member)| {
                let declaring = Instance { class: declaring.to_vec(), arguments: Vec::new() };
                let declaring = type_text(&tables.templates, &tables.interfaces, &Concrete::Object(declaring));
                let made = member.accessors.zip(declaring).map(|(runs, declaring)| {
                    let accessor = |kind: &str, runs: bool| {
                        if !runs {
                            return mir::Expression::Null(Type::Object);
                        }
                        let hook = [b"$".as_slice(), &member.name, b"::", kind.as_bytes()].concat();
                        let values = vec![
                            mir::Expression::Text(text.clone()),
                            mir::Expression::Text(declaring.clone()),
                            mir::Expression::Text(hook),
                            mir::Expression::List(Element::Counted, Vec::new()),
                        ];

                        mir::Expression::New(built.class, built.constructor, values)
                    };
                    let get = mir::Expression::Binary(
                        mir::Binary::Equal,
                        Type::Int,
                        Box::new(mir::Expression::Local(which)),
                        Box::new(mir::Expression::Int(0)),
                    );

                    mir::Expression::Conditional(
                        Box::new(get),
                        Box::new(accessor("get", runs[0])),
                        Box::new(accessor("set", runs[1])),
                    )
                });

                (member.name.clone(), made.unwrap_or_else(unread))
            });
            arms.push((text.clone(), by_text(properties.collect(), name, &unread())));
        }
        let found = by_text(arms, held, &unread());
        let locals = vec![Type::Text, Type::Text, Type::Int];

        Ok(tables.reflecting(ACCESSORS, 3, locals, Type::Object, found))
    }

    /// What `ClassMembers.isInitialized` gives: whether the property or field `name` of the class `declaring` names
    /// holds a value on `receiver`, which only a `late` one may not.
    pub(super) fn holds_value(
        &self,
        body: &mut Body<'_>,
        read: [&Expression<'program>; 3],
    ) -> Result<mir::Expression, Unsupported> {
        let mut arguments = Vec::new();
        for value in read {
            arguments.push(self.expression(body, value)?);
        }
        let function = match body.tables.reflection(INITIALIZED) {
            Some(function) => function,
            None => self.initialized_function(body.tables),
        };

        Ok(mir::Expression::Call(function, arguments))
    }

    fn initialized_function(&self, tables: &Tables) -> mir::FunctionId {
        let [held, name, receiver] = [0, 1, 2].map(mir::Local);
        let unread = || thrown("`isInitialized` of this property is not compiled yet.", Type::Bool);
        let mut arms = Vec::new();
        for (instance, text) in classes(tables) {
            let Some((members, _)) = listed(tables, &instance) else {
                continue;
            };
            let found = members.into_iter().map(|(declaring, member)| {
                let late = tables.templates.get(declaring).is_some_and(|class| class.unset.contains(&member.name));
                let declaring = Instance { class: declaring.to_vec(), arguments: Vec::new() };
                // An object made with no member set leaves an `init` one empty, which only a counted value can say.
                let empty = member.is_init
                    && member.initial.is_none()
                    && !matches!(member.written, Some(Written::Nullable(_)))
                    && self
                        .info(tables, &declaring)
                        .is_some_and(|class| class.fields.get(&member.name).is_some_and(|(_, kind)| kind.is_counted()));
                if !late && !empty {
                    return (member.name.clone(), mir::Expression::Bool(true));
                }
                let written = self.info(tables, &declaring).and_then(|class| {
                    let (index, _) = class.fields.get(&member.name)?;
                    let classes = self.classes_extending(tables, &declaring.class)?;
                    let value = || Box::new(mir::Expression::Local(receiver));
                    let boxed = mir::Expression::Boxed(Type::Object, value());
                    let held = mir::Expression::IsOf(classes, Box::new(boxed));
                    let written = mir::Expression::IsWritten(value(), class.id, *index);

                    Some(mir::Expression::Conditional(Box::new(held), Box::new(written), Box::new(unread())))
                });

                (member.name.clone(), written.unwrap_or_else(unread))
            });
            arms.push((text, by_text(found.collect(), name, &unread())));
        }
        let found = by_text(arms, held, &unread());
        let locals = vec![Type::Text, Type::Text, Type::Object];

        tables.reflecting(INITIALIZED, 3, locals, Type::Bool, found)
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
            // An interface stores no field.
            if fields && tables.interfaces.contains_key(&instance.class) {
                arms.push((text, empty()));
                continue;
            }
            let Some((members, arguments)) = listed(tables, &instance) else {
                arms.push((text, none()));
                continue;
            };
            let wanted =
                members.into_iter().filter(|(_, member)| if fields { member.stored } else { !member.is_field });
            let described = wanted.map(|(declaring, member)| {
                // Each set of type arguments keeps statics of its own, so a static names the class that holds them.
                let held = if member.is_static && declaring == instance.class.as_slice() {
                    instance.clone()
                } else {
                    library(declaring)
                };
                let declaring = type_text(&tables.templates, &tables.interfaces, &Concrete::Object(held))?;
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
            let read = || {
                let declared = tables.templates.get(&instance.class)?;
                let text = |written: &Written| definition_text(tables, declared, written);
                let written = member.written.as_ref()?;

                if member.names.is_empty() { text(written) } else { tuple_text(&member.names, written, &text) }
            };
            let kind = member_type(tables, member, &arguments).or_else(|| instance.arguments.is_empty().then(read)?);

            (member.name.clone(), kind.map_or_else(unread, mir::Expression::Text))
        });
        arms.push((text, by_text(types.collect(), name, &unread())));
    }
    let found = by_text(arms, held, &unread());

    tables.reflecting(PROPERTY_TYPE, 2, vec![Type::Text, Type::Text], Type::Text, found)
}

/// The text of the class value of the type of `member`, with `arguments` for its class's type parameters.
fn member_type(tables: &Tables, member: &Member, arguments: &[(Vec<u8>, Concrete)]) -> Option<Vec<u8>> {
    let text = |written: &Written| {
        let text = type_text(&tables.templates, &tables.interfaces, &written.with(arguments)?)?;
        // The bound of a type parameter says `Any?` where none is written, which no other type does.
        let kept = text.windows(7).filter(|window| *window == b" : Any?").count();
        let rest = text.len() - kept * 7;
        let alone = text.split(|byte| !byte.is_ascii_alphanumeric() && *byte != b'\\').filter(|word| *word == b"Any");

        (alone.count() == kept && rest > 0).then_some(text)
    };
    let written = member.own.as_ref().or(member.written.as_ref());
    // The checker's text leaves out the names of a tuple's elements, which the class value keeps.
    if !member.names.is_empty() {
        return tuple_text(&member.names, written?, &text);
    }

    member.spelled.clone().or_else(|| text(written?))
}

/// The names of the elements of the tuple type `hint` writes, empty where it names none.
fn element_names(hint: &Hint<'_>) -> Vec<Option<Vec<u8>>> {
    match hint {
        Hint::Nullable(nullable) => element_names(nullable.hint),
        Hint::Tuple(tuple) if tuple.elements.iter().any(|element| element.name.is_some()) => {
            tuple.elements.iter().map(|element| element.name.as_ref().map(|name| name.value.to_vec())).collect()
        }
        _ => Vec::new(),
    }
}

/// The text of the class value of a tuple type whose elements have these names, each element's type as `text` gives it.
fn tuple_text(
    names: &[Option<Vec<u8>>],
    written: &Written,
    text: &impl Fn(&Written) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    match written {
        Written::Nullable(held) => Some([tuple_text(names, held, text)?.as_slice(), b"?"].concat()),
        Written::Tuple(elements) => {
            let elements = elements.iter().zip(names).map(|(element, name)| {
                let suffix = name.as_ref().map(|name| [b" ".as_slice(), name].concat());

                Some([text(element)?, suffix.unwrap_or_default()].concat())
            });
            let elements = elements.collect::<Option<Vec<_>>>()?;

            Some([b"[".as_slice(), &elements.join(&b", "[..]), b"]"].concat())
        }
        _ => None,
    }
}

/// The text of the class value of a type as `declared`, a generic class named without its arguments, writes it: each
/// type parameter by its name and its bound. None for a type that is not compiled.
fn definition_text(tables: &Tables, declared: &Declared, written: &Written) -> Option<Vec<u8>> {
    let text = |written: &Written| definition_text(tables, declared, written);
    let wrapped = |name: &[u8], arguments: &[&Written]| {
        let arguments = arguments.iter().copied().map(text).collect::<Option<Vec<_>>>()?;

        Some([name, b"<", &arguments.join(&b", "[..]), b">"].concat())
    };

    match written {
        Written::Parameter(name) => {
            let at = declared.type_parameters.iter().position(|parameter| parameter == name)?;
            let bound = declared.bounds.get(at)?.as_ref()?.with(&[])?;
            let bound = type_text(&tables.templates, &tables.interfaces, &bound)?;

            Some([name.as_slice(), b" : ", &bound].concat())
        }
        Written::Nullable(held) if matches!(**held, Written::Parameter(_)) => {
            Some([b"(", text(held)?.as_slice(), b")?"].concat())
        }
        Written::List(element) => wrapped(b"List", &[element]),
        Written::Set(element) => wrapped(b"Set", &[element]),
        Written::Map(key, value) => wrapped(b"Map", &[key, value]),
        written => declared_text(tables, &written.with(&[])?),
    }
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
/// are not compiled yet: an interface's. A generic class named without its arguments gives none for its parameters.
pub(super) fn listed<'tables>(tables: &'tables Tables, instance: &Instance) -> Option<Listed<'tables>> {
    let template = tables.templates.get(&instance.class)?;
    // A class value without type arguments reads each type parameter as itself.
    let given = if instance.arguments.is_empty() {
        parameters(&tables.templates, &tables.interfaces, template)
    } else {
        instance.arguments.clone()
    };
    let mut arguments = bound(&template.type_parameters, &given)?;
    arguments.push((SELF.to_vec(), Concrete::Object(instance.clone())));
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
    // A static that keeps no value is no property of PHP's, so it follows the others too.
    members.sort_by_key(|(_, member)| (member.is_extern, member.is_static && !member.has_storage));

    Some((members, arguments))
}

/// Whether a property with `hooks` runs a `get` and a `set`. One with `willSet` or `didSet` runs both.
fn accessors_run(hooks: &PropertyHookList<'_>) -> [bool; 2] {
    let observed = hooks.hooks.iter().any(PropertyHook::is_observer);
    let runs = |name: &[u8]| {
        let body = |hook: &PropertyHook<'_>| matches!(hook.body, PropertyHookBody::Concrete(_));

        observed || hooks.hooks.iter().any(|hook| hook.name.value == name && body(hook))
    };

    [runs(b"get"), runs(b"set")]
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
