//! `Class<T>.methods()`, `method(name)` and what a `Method` reads of itself: a method of the class of a class value,
//! spec section 25.

use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_hash::HashMap;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::ModifierSequenceExt;
use mago_word::word;

use super::Body;
use super::CONSTRUCTOR;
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
use super::inheritance;
use super::members::classes;
use super::members::declared_text;
use super::members::listed as listed_members;
use super::members::thrown;
use super::names_of;
use super::names_self;
use super::reflect::by_text;
use super::type_of::type_text;
use super::variable_name;
use crate::fixed::FixedBytes;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

const METHODS: &str = "methods";
const METHOD: &str = "method";
const METHOD_TYPE: &str = "methodType";
const VISIBILITY: &str = "methodVisibility";
const PARAMETERS: &str = "parameters";
const FACTS: [&str; 4] = ["methodIsStatic", "methodIsVirtual", "methodIsAbstract", "methodIsOverride"];

/// A method a class declares.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "llvm", derive(serde::Serialize, serde::Deserialize))]
pub(super) struct Method {
    pub(super) name: Vec<u8>,
    /// The name of its case of `Visibility`.
    #[cfg_attr(feature = "llvm", serde(with = "crate::fixed::bytes"))]
    pub(super) visibility: FixedBytes,
    /// Whether it is static, virtual, abstract and an override, in [`FACTS`]' order.
    facts: [bool; 4],
    returns: Typed,
    pub(super) parameters: Vec<Parameter>,
    /// The classes of its effects, spec section 29, or none for a method that may have every effect.
    pub(super) effects: Option<Vec<Vec<u8>>>,
}

#[derive(Debug, Clone)]
#[cfg_attr(feature = "llvm", derive(serde::Serialize, serde::Deserialize))]
pub(super) struct Parameter {
    pub(super) name: Vec<u8>,
    kind: Typed,
    variadic: bool,
    /// Its default, where it has one, and none inside for one that is not compiled.
    pub(super) default: Option<Option<Fallback>>,
}

#[derive(Debug, Clone)]
#[cfg_attr(feature = "llvm", derive(serde::Serialize, serde::Deserialize))]
enum Typed {
    /// A type named by the text of its class value: one that names no type parameter.
    Named(Vec<u8>),
    /// None for a type that is not compiled.
    Written(Option<Written>),
}

impl Method {
    pub(super) fn is_static(&self) -> bool {
        self.facts[0]
    }

    /// Whether every class of the app may call it, declared by `class`: a public one, and an `internal` one of a class
    /// in the root namespace, which every namespace of the app is below.
    pub(super) fn reached(&self, class: &[u8]) -> bool {
        let rooted = class.split(|byte| *byte == b'.').count() == 2;

        self.visibility == b"Public" || (self.visibility == b"Internal" && rooted)
    }

    /// Whether code of the class `caller` may call it, declared by the class `class`, both by their keys.
    pub(super) fn reached_from(&self, templates: &HashMap<Vec<u8>, Declared>, class: &[u8], caller: &[u8]) -> bool {
        reaches(templates, self.visibility, class, caller)
    }
}

/// Whether the class `caller` reaches a member of `class` of the visibility.
pub(super) fn reaches(templates: &HashMap<Vec<u8>, Declared>, visibility: &[u8], class: &[u8], caller: &[u8]) -> bool {
    let namespace = |key: &[u8]| {
        let end = key.iter().rposition(|byte| *byte == b'\\').unwrap_or_default();

        key[..=end].to_vec()
    };
    match visibility {
        b"Private" => caller == class,
        b"Protected" => inheritance::is_a(templates, caller, class),
        b"Internal" => namespace(caller).starts_with(&namespace(class)),
        _ => true,
    }
}

/// The classes a list builds its values of.
pub(super) struct Built<'tables> {
    pub(super) class: mir::ClassId,
    pub(super) constructor: mir::FunctionId,
    visibility: mir::ClassId,
    cases: &'tables [(Vec<u8>, Option<mir::CaseValue>)],
}

impl<'program> Front<'program, '_> {
    /// The methods `class` declares, in the order it declares them, without its constructor.
    pub(super) fn declared_reflected_methods(&self, class: Item<'program>, type_parameters: &[Vec<u8>]) -> Vec<Method> {
        let key = self.codebase.class_key(word(self.checked.names().get(class.name)));
        let Some(owner) = self.codebase.get_class_like(key) else {
            return Vec::new();
        };
        let sealed = self.codebase.is_enum_or_final_class(key);
        let declared = class.members.iter().filter_map(|member| match member {
            ClassLikeMember::Method(method) if method.name.value != class.name.value => Some(method),
            _ => None,
        });
        let methods = declared.filter_map(|method| {
            let lowered = word(method.name.value.to_ascii_lowercase());
            let metadata = self.codebase.get_method(key, lowered)?.method_metadata.as_ref()?;
            let visibility: &[u8] = if metadata.visibility.is_private() {
                b"Private"
            } else if metadata.visibility.is_protected() {
                b"Protected"
            } else if self.codebase.get_method(key, lowered)?.flags.is_internal_reach()
                || owner.flags.is_internal_reach()
            {
                b"Internal"
            } else {
                b"Public"
            };
            let scope = [type_parameters, &names_of(method.type_parameters)].concat();
            let returns = match method.return_type_hint.as_ref().map(|hint| &hint.hint) {
                Some(Hint::Void(_)) => Typed::Named(b"void".to_vec()),
                Some(Hint::Never(_)) => Typed::Named(b"never".to_vec()),
                hint => self.typed(hint, &scope),
            };
            // A default that is not compiled refuses only the read of it.
            let mut defaults = self.optional(method).unwrap_or_default().into_iter();
            let parameters = method.parameter_list.parameters.iter().map(|parameter| Parameter {
                name: variable_name(parameter.variable.name),
                kind: self.typed(parameter.hint.as_ref(), &scope),
                variadic: parameter.ellipsis.is_some(),
                default: parameter.default_value.is_some().then(|| defaults.next()),
            });
            let (_, is_abstract) = inheritance::dispatch(&method.modifiers);
            let facts = [
                method.modifiers.contains_static(),
                !sealed && !metadata.is_final && !metadata.visibility.is_private(),
                is_abstract,
                method.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Override(_))),
            ];

            let id = FunctionLikeIdentifier::Method(key, lowered);
            let solved = self.effects.and_then(|effects| effects.function_effects(self.codebase, &id));
            let effects = solved.map(|effects| effects.iter().map(|effect| effect.as_bytes().to_vec()).collect());

            Some(Method {
                name: method.name.value.to_vec(),
                visibility,
                facts,
                returns,
                parameters: parameters.collect(),
                effects,
            })
        });

        let mut methods: Vec<Method> = methods.collect();
        // The `parse` the compiler writes follows the methods the class declares, spec section 10.
        if self.codebase.parses(key) && !methods.iter().any(|method| method.name == b"parse") {
            methods.push(Method {
                // A `parse` builds an object, so it has no effects, spec section 29.
                effects: Some(Vec::new()),
                name: b"parse".to_vec(),
                visibility: b"Public",
                facts: [true, false, false, false],
                returns: Typed::Named(b"Sharp\\Result".to_vec()),
                parameters: vec![Parameter {
                    name: b"value".to_vec(),
                    kind: Typed::Named(b"Map<string, Any?>|Object".to_vec()),
                    variadic: false,
                    default: None,
                }],
            });
        }

        methods
    }

    fn typed(&self, hint: Option<&Hint<'program>>, scope: &[Vec<u8>]) -> Typed {
        if let Some(hint) = hint.filter(|hint| names_self(hint)) {
            return Typed::Written(self.written(hint, &[scope, &[SELF.to_vec()]].concat()).ok());
        }
        match hint.and_then(|hint| self.hint_text(hint)) {
            Some(text) => Typed::Named(text),
            None => Typed::Written(hint.and_then(|hint| self.written(hint, scope).ok())),
        }
    }

    /// The `Method`s of the class the value of `object` names, or the one `name` gives the name of, or null.
    pub(super) fn method_list(
        &self,
        body: &mut Body<'_>,
        object: &Expression<'program>,
        name: Option<&Expression<'program>>,
    ) -> Result<mir::Expression, Unsupported> {
        let mut arguments = vec![self.expression(body, object)?];
        let what = match name {
            Some(name) => {
                arguments.push(self.expression(body, name)?);
                METHOD
            }
            None => METHODS,
        };
        let function = match body.tables.reflection(what) {
            Some(function) => function,
            None => self.method_list_function(body.tables, what, object)?,
        };

        Ok(mir::Expression::Call(function, arguments))
    }

    /// What `Internal.methodType`, `Internal.methodVisibility` or `Internal.parameters`, as `what` names it, gives of
    /// the method `name` of the class value `read_on`.
    pub(super) fn method_read(
        &self,
        body: &mut Body<'_>,
        what: &[u8],
        read_on: &Expression<'program>,
        name: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let arguments = vec![self.expression(body, read_on)?, self.expression(body, name)?];
        let function = match what {
            b"methodType" => match body.tables.reflection(METHOD_TYPE) {
                Some(function) => function,
                None => method_type_function(body.tables),
            },
            b"methodVisibility" => match body.tables.reflection(VISIBILITY) {
                Some(function) => function,
                None => self.method_visibility_function(body.tables, read_on)?,
            },
            _ => match body.tables.reflection(PARAMETERS) {
                Some(function) => function,
                None => self.parameters_function(body.tables, read_on)?,
            },
        };

        Ok(mir::Expression::Call(function, arguments))
    }

    pub(super) fn built<'tables>(&self, tables: &'tables Tables, class: &[u8]) -> Option<Built<'tables>> {
        let library = |name: &[u8]| Instance { class: name.to_vec(), arguments: Vec::new() };
        let built = library(class);
        let info = self.info(tables, &built)?;
        let constructor = self.method_of(tables, &built, CONSTRUCTOR, Vec::new())?;
        let visibility = self.info(tables, &library(b"sharp\\visibility"))?;
        let cases = &tables.templates.get(b"sharp\\visibility".as_slice())?.cases;

        Some(Built { class: info.id, constructor: constructor.id, visibility: visibility.id, cases })
    }

    fn method_list_function(
        &self,
        tables: &Tables,
        what: &'static str,
        object: &Expression<'program>,
    ) -> Result<mir::FunctionId, Unsupported> {
        let Some(built) = self.built(tables, b"sharp\\method") else {
            return self.refuse(object, "`methods()` without the classes it gives");
        };
        let new = |text: &[u8], declaring: &[u8], method: &Method| {
            let values = vec![
                mir::Expression::Text(text.to_vec()),
                mir::Expression::Text(declaring.to_vec()),
                mir::Expression::Text(method.name.clone()),
                mir::Expression::List(Element::Counted, Vec::new()),
            ];

            mir::Expression::New(built.class, built.constructor, values)
        };
        let [held, name] = [0, 1].map(mir::Local);
        let single = what == METHOD;
        let gives = if single { Type::Object } else { Type::List(Element::Counted) };
        let unread = || thrown(&format!("`{what}()` of this class is not compiled yet."), gives);
        let empty = || {
            if single {
                mir::Expression::Null(Type::Object)
            } else {
                mir::Expression::List(Element::Counted, Vec::new())
            }
        };
        let mut arms = Vec::new();
        for (instance, text) in classes(tables) {
            let Some(methods) = listed(tables, &instance) else {
                arms.push((text, unread()));
                continue;
            };
            let found = if single {
                let named =
                    methods.iter().map(|(declaring, method)| (method.name.clone(), new(&text, declaring, method)));

                by_text(named.collect(), name, &empty())
            } else {
                let all = methods.iter().map(|(declaring, method)| new(&text, declaring, method));

                mir::Expression::List(Element::Counted, all.collect())
            };
            arms.push((text, found));
        }
        let found = by_text(arms, held, &empty());
        let locals = vec![Type::Text; if single { 2 } else { 1 }];

        Ok(tables.reflecting(what, locals.len(), locals, gives, found))
    }

    fn method_visibility_function(
        &self,
        tables: &Tables,
        object: &Expression<'program>,
    ) -> Result<mir::FunctionId, Unsupported> {
        let Some(built) = self.built(tables, b"sharp\\method") else {
            return self.refuse(object, "`visibility` without the classes it gives");
        };

        Ok(by_method(tables, VISIBILITY, Type::Object, |_, _, method| {
            let case = built.cases.iter().position(|(held, _)| held == method.visibility)?;

            Some(mir::Expression::Case(built.visibility, case))
        }))
    }

    fn parameters_function(
        &self,
        tables: &Tables,
        object: &Expression<'program>,
    ) -> Result<mir::FunctionId, Unsupported> {
        let Some(built) = self.built(tables, b"sharp\\parameter") else {
            return self.refuse(object, "`parameters()` without the classes it gives");
        };
        let gives = Type::List(Element::Counted);

        Ok(by_method(tables, PARAMETERS, gives, |instance, declaring, method| {
            let template = tables.templates.get(&instance.class)?;
            let mut arguments = bound(&template.type_parameters, &instance.arguments)?;
            arguments.push((SELF.to_vec(), Concrete::Object(instance.clone())));
            let parameters = method.parameters.iter().zip(0..).map(|(parameter, position)| {
                let kind = class_text(tables, &parameter.kind, &arguments)?;
                let values = vec![
                    mir::Expression::Text(declaring.to_vec()),
                    mir::Expression::Text(method.name.clone()),
                    mir::Expression::Int(position),
                    mir::Expression::Text(parameter.name.clone()),
                    mir::Expression::Text(kind),
                    mir::Expression::Bool(parameter.variadic || parameter.default.is_some()),
                    mir::Expression::Bool(parameter.variadic),
                    mir::Expression::Bool(parameter.default.is_some()),
                ];

                Some(mir::Expression::New(built.class, built.constructor, values))
            });
            let parameters = parameters.collect::<Option<Vec<_>>>()?;

            Some(mir::Expression::List(Element::Counted, parameters))
        }))
    }

    /// `Internal.methodFacts(readOn, name)[fact]`: whether the method is static, virtual, abstract or an override.
    pub(super) fn method_fact(
        &self,
        body: &mut Body<'_>,
        read_on: &Expression<'program>,
        name: &Expression<'program>,
        fact: usize,
    ) -> Result<mir::Expression, Unsupported> {
        let arguments = vec![self.expression(body, read_on)?, self.expression(body, name)?];
        let Some(what) = FACTS.get(fact).copied() else {
            return self.refuse(name, "This fact of a method");
        };
        let function = body.tables.reflection(what).unwrap_or_else(|| {
            by_method(body.tables, what, Type::Bool, |_, _, method| {
                method.facts.get(fact).map(|value| mir::Expression::Bool(*value))
            })
        });

        Ok(mir::Expression::Call(function, arguments))
    }
}

fn method_type_function(tables: &Tables) -> mir::FunctionId {
    by_method(tables, METHOD_TYPE, Type::Text, |instance, _, method| {
        let template = tables.templates.get(&instance.class)?;
        let mut arguments = bound(&template.type_parameters, &instance.arguments)?;
        arguments.push((SELF.to_vec(), Concrete::Object(instance.clone())));

        class_text(tables, &method.returns, &arguments).map(mir::Expression::Text)
    })
}

/// The `get` and the `set` each property of the class of `instance` runs, as methods that `methods()` does not list: a
/// property's `Method`s are named `$name::get` and `$name::set`.
pub(super) fn accessor_methods(tables: &Tables, instance: &Instance) -> Vec<(Vec<u8>, Method)> {
    let Some((members, _)) = listed_members(tables, instance) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (declaring, member) in members {
        let Some(runs) = member.accessors.filter(|_| !member.is_field) else {
            continue;
        };
        let owner = Instance { class: declaring.to_vec(), arguments: Vec::new() };
        let Some(text) = type_text(&tables.templates, &tables.interfaces, &Concrete::Object(owner)) else {
            continue;
        };
        for (set, runs) in runs.into_iter().enumerate() {
            let (hook, visibility, returns, parameters) = if set == 1 {
                let value = Parameter {
                    name: b"value".to_vec(),
                    kind: Typed::Written(member.written.clone()),
                    variadic: false,
                    default: None,
                };

                (b"set".as_slice(), member.writer, Typed::Named(b"void".to_vec()), vec![value])
            } else {
                (b"get".as_slice(), Some(member.visibility), Typed::Written(member.written.clone()), Vec::new())
            };
            let Some(visibility) = visibility.filter(|_| runs) else {
                continue;
            };
            found.push((
                text.clone(),
                Method {
                    name: [b"$".as_slice(), &member.name, b"::", hook].concat(),
                    visibility,
                    facts: [member.is_static, false, false, false],
                    returns,
                    parameters,
                    effects: Some(Vec::new()),
                },
            ));
        }
    }

    found
}

/// The text of the class value of `typed`, with `arguments` for the class's type parameters.
fn class_text(tables: &Tables, typed: &Typed, arguments: &[(Vec<u8>, Concrete)]) -> Option<Vec<u8>> {
    match typed {
        Typed::Named(text) => Some(text.clone()),
        Typed::Written(written) => declared_text(tables, &written.as_ref()?.with(arguments)?),
    }
}

/// Writes the function that gives `value` of a method by the class value it is read on and its name.
fn by_method(
    tables: &Tables,
    what: &'static str,
    gives: Type,
    value: impl Fn(&Instance, &[u8], &Method) -> Option<mir::Expression>,
) -> mir::FunctionId {
    let [held, name] = [0, 1].map(mir::Local);
    let unread = || thrown("This fact of this method is not compiled yet.", gives);
    let mut arms = Vec::new();
    for (instance, text) in classes(tables) {
        let Some(methods) = listed(tables, &instance) else {
            continue;
        };
        let accessors = accessor_methods(tables, &instance);
        let values = methods.into_iter().map(|(declaring, method)| (declaring, method.clone())).chain(accessors);
        let values = values.map(|(declaring, method)| {
            (method.name.clone(), value(&instance, &declaring, &method).unwrap_or_else(unread))
        });
        arms.push((text, by_text(values.collect(), name, &unread())));
    }
    let found = by_text(arms, held, &unread());

    tables.reflecting(what, 2, vec![Type::Text, Type::Text], gives, found)
}

/// The methods of the class of `instance`, its own first and then those it inherits, each with the text of the class
/// that declares it, or none for a class whose methods are not compiled yet.
pub(super) fn listed<'tables>(tables: &'tables Tables, instance: &Instance) -> Option<Vec<(Vec<u8>, &'tables Method)>> {
    let mut class: &Declared = tables.templates.get(&instance.class)?;
    let mut methods: Vec<(Vec<u8>, &Method)> = Vec::new();
    loop {
        let declaring = Instance { class: class.key.clone(), arguments: Vec::new() };
        let declaring = type_text(&tables.templates, &tables.interfaces, &Concrete::Object(declaring))?;
        for method in &class.reflected_methods {
            if !methods.iter().any(|(_, held)| held.name == method.name) {
                methods.push((declaring.clone(), method));
            }
        }
        let Some(base) = &class.base else {
            return Some(methods);
        };
        class = tables.templates.get(base)?;
        // What a generic base's methods read is not compiled yet.
        if !class.type_parameters.is_empty() {
            return None;
        }
    }
}
