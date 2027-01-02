//! `Class<T>.constructor()`: the `Constructor` of the class a class value names, with each `Parameter` it takes.

use std::sync::PoisonError;

use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_word::word;

use super::Body;
use super::CONSTRUCTOR;
use super::Concrete;
use super::Fallback;
use super::Front;
use super::Instance;
use super::Item;
use super::Tables;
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

const CONSTRUCTORS: &str = "constructor";
const JOINED: &str = "joined";
const DEFAULT_VALUE: &str = "defaultValue";

/// Each method of a class by its name, with the name of each of its parameters and its default, where it has one, and
/// none inside for one that is not compiled.
type Defaults<'tables> = Vec<(&'tables [u8], Vec<(&'tables Vec<u8>, Option<Option<&'tables Fallback>>)>)>;

/// What a `Constructor` says of the constructor a class declares.
#[derive(Debug, Clone)]
pub(super) struct Reflected {
    /// The class that declares it.
    declaring: Vec<u8>,
    /// The name of its case of `Visibility`.
    visibility: &'static [u8],
    pub(super) parameters: Vec<Taken>,
}

#[derive(Debug, Clone)]
pub(super) struct Taken {
    pub(super) name: Vec<u8>,
    /// The type the parameter is written with, which a variadic one gives each of its values.
    pub(super) written: Written,
    /// The PHP# text of that type, where it names no type parameter.
    pub(super) spelled: Option<Vec<u8>>,
    variadic: bool,
    pub(super) default: Option<Fallback>,
}

impl Reflected {
    /// Whether every class of the program reaches the constructor.
    pub(super) fn reached(&self) -> bool {
        matches!(self.visibility, b"Public" | b"Internal")
    }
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
                spelled: self.checked.types().declared_text(hint).map(String::into_bytes),
                variadic: parameter.ellipsis.is_some(),
                default: if parameter.default_value.is_some() { defaults.next() } else { None },
            });
        }

        Ok(Some(Reflected { declaring: self.key(class), visibility, parameters }))
    }

    /// What `constructor()` gives of the one a struct with a backing type has where it declares none: it takes the value.
    pub(super) fn reflected_backing(
        &self,
        class: Item<'program>,
        backing: &Hint<'program>,
        type_parameters: &[Vec<u8>],
    ) -> Result<Reflected, Unsupported> {
        let name = self.codebase.class_key(word(self.checked.names().get(class.name)));
        let owner = self.codebase.get_class_like(name);
        let internal = owner.is_some_and(|owner| owner.flags.is_internal_reach());
        let value = Taken {
            name: b"value".to_vec(),
            written: self.written(backing, type_parameters)?,
            spelled: match backing {
                Hint::Integer(_) => Some(b"int".to_vec()),
                Hint::String(_) => Some(b"string".to_vec()),
                _ => self.checked.types().declared_text(backing).map(String::into_bytes),
            },
            variadic: false,
            default: None,
        };

        Ok(Reflected {
            declaring: self.key(class),
            visibility: if internal { b"Internal" } else { b"Public" },
            parameters: vec![value],
        })
    }

    /// The default of the parameter at `position` of the constructor the class `declaring` declares, as
    /// `Parameter.defaultValue()` gives it. Each default the compiler takes runs no code.
    pub(super) fn default_value(
        &self,
        body: &mut Body<'_>,
        declaring: &Expression<'program>,
        method: &Expression<'program>,
        position: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let class = self.expression(body, declaring)?;
        let named = self.expression(body, method)?;
        let index = self.expression(body, position)?;
        let function = match body.tables.reflection(DEFAULT_VALUE) {
            Some(function) => function,
            None => self.defaults_function(body.tables, declaring)?,
        };

        Ok(mir::Expression::Call(function, vec![class, named, index]))
    }

    /// The function that gives the default of a parameter from the class that declares it, its method and its position.
    fn defaults_function(&self, tables: &Tables, node: &Expression<'program>) -> Result<mir::FunctionId, Unsupported> {
        let [held, of, at] = [0, 1, 2].map(mir::Local);
        let thrown = |exception: mir::Exception, message: Vec<u8>| {
            let message = Box::new(mir::Expression::Text(message));

            mir::Expression::Throw(Box::new(mir::Expression::Exception(exception, message)), Type::Mixed)
        };
        // A default is read of a `Parameter`, so what no method below matches is a parameter with none.
        let missing = |parameter: &[u8], method: &[u8]| {
            let message = [
                b"`defaultValue` reads a parameter that has a default, and `".as_slice(),
                parameter,
                b"` of `",
                method,
                b"` has none.",
            ];

            thrown(mir::Exception::ArgumentOutOfRange, message.concat())
        };
        let mut arms = Vec::new();
        for (key, template) in &tables.templates {
            let class = Concrete::Object(Instance { class: key.clone(), arguments: Vec::new() });
            let Some(text) = type_text(&tables.templates, &tables.interfaces, &class) else {
                continue;
            };
            let constructor =
                template.reflected.as_ref().filter(|reflected| reflected.declaring == *key).map(|reflected| {
                    let taken = reflected.parameters.iter();
                    let defaults = taken.map(|taken| (&taken.name, taken.default.as_ref().map(Some))).collect();

                    (CONSTRUCTOR, defaults)
                });
            let declared = template.reflected_methods.iter().map(|method| {
                let taken = method.parameters.iter();
                let defaults = taken.map(|taken| (&taken.name, taken.default.as_ref().map(Option::as_ref))).collect();

                (method.name.as_slice(), defaults)
            });
            let methods: Defaults<'_> = constructor.into_iter().chain(declared).collect();
            let mut of_class = missing(b"", b"");
            for (method, parameters) in methods {
                let mut found = missing(b"", method);
                for ((name, default), position) in parameters.into_iter().zip(0..) {
                    let value = match default {
                        Some(Some(default)) => match boxed_default(default) {
                            Some(value) => value,
                            None => return self.refuse(node, "This default value as an `Any`"),
                        },
                        Some(None) => {
                            let message = [b"`defaultValue` of `".as_slice(), name, b"` is not compiled yet."];

                            thrown(mir::Exception::Error, message.concat())
                        }
                        None => missing(name, method),
                    };
                    let same = mir::Expression::Binary(
                        mir::Binary::Equal,
                        Type::Int,
                        Box::new(mir::Expression::Local(at)),
                        Box::new(mir::Expression::Int(position)),
                    );
                    found = mir::Expression::Conditional(Box::new(same), Box::new(value), Box::new(found));
                }
                let named = mir::Expression::Binary(
                    mir::Binary::Equal,
                    Type::Text,
                    Box::new(mir::Expression::Local(of)),
                    Box::new(mir::Expression::Text(method.to_vec())),
                );
                of_class = mir::Expression::Conditional(Box::new(named), Box::new(found), Box::new(of_class));
            }
            arms.push((text, of_class));
        }
        let found = by_text(arms, held, &missing(b"", b""));
        let locals = vec![Type::Text, Type::Text, Type::Int];

        Ok(tables.reflecting(DEFAULT_VALUE, 3, locals, Type::Mixed, found))
    }

    /// The `Constructor` of the class the value of `object` names, or null for a class with none. The classes it can
    /// name are those the program makes, and each class it declares.
    pub(super) fn constructor_of(
        &self,
        body: &mut Body<'_>,
        object: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let value = self.expression(body, object)?;
        let function = match body.tables.reflection(CONSTRUCTORS) {
            Some(function) => function,
            None => self.constructors_function(body.tables, object)?,
        };

        Ok(mir::Expression::Call(function, vec![value]))
    }

    /// The function that gives the `Constructor` of the class a class value names.
    fn constructors_function(
        &self,
        tables: &Tables,
        object: &Expression<'program>,
    ) -> Result<mir::FunctionId, Unsupported> {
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
        let declared = tables.templates.keys().map(|key| library(key));
        let mut instances: Vec<Instance> = tables.classes.keys().cloned().chain(declared).collect();
        instances.sort();
        instances.dedup();
        let mut arms = Vec::new();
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

                mir::Expression::Throw(Box::new(error), Type::Object)
            });
            arms.push((text, described));
        }
        let found = by_text(arms, mir::Local(0), &mir::Expression::Null(Type::Object));

        Ok(tables.reflecting(CONSTRUCTORS, 1, vec![Type::Text], Type::Object, found))
    }
}

impl Tables {
    /// The function of the program that reads `what`, once one is written.
    pub(super) fn reflection(&self, what: &str) -> Option<mir::FunctionId> {
        self.added.lock().unwrap_or_else(PoisonError::into_inner).reflections.get(what).copied()
    }

    /// Keeps the number of the function that reads `what`, so each later read of it calls that function.
    pub(super) fn keep_reflection(&self, what: String, function: mir::FunctionId) {
        self.added.lock().unwrap_or_else(PoisonError::into_inner).reflections.insert(what, function);
    }

    /// The text the parts make, joined in a function of its own. Each `Join` takes room on the stack of its function for
    /// its parts, and a function with an arm for each property of a program would take it for them all.
    pub(super) fn joined(&self, mut parts: Vec<mir::Expression>) -> mir::Expression {
        const AT_ONCE: usize = 4;

        let function = self.reflection(JOINED).unwrap_or_else(|| {
            let locals = vec![Type::Text; AT_ONCE];
            let read = (0..AT_ONCE).map(|at| mir::Expression::Local(mir::Local(at))).collect();

            self.reflecting(JOINED, AT_ONCE, locals, Type::Text, mir::Expression::Join(read))
        });
        if parts.len() > AT_ONCE {
            let rest = parts.split_off(AT_ONCE - 1);
            parts.push(self.joined(rest));
        }
        parts.resize(AT_ONCE, mir::Expression::Text(Vec::new()));

        mir::Expression::Call(function, parts)
    }

    /// Writes the function of the number, which [`Self::number_function`] gave.
    pub(super) fn write_reflection(
        &self,
        name: &str,
        number: mir::FunctionId,
        parameters: usize,
        locals: Vec<Type>,
        returns: Type,
        body: Vec<mir::Statement>,
    ) {
        let name = format!("{name}${}", number.0).into_bytes();
        let returns = Some(returns);
        let function = mir::Function { name, parameters, locals, returns, asynchronous: false, yields: None, body };
        self.write_function(number, function);
    }

    /// Writes the function of the program that reads `what` of a class, which gives `found`.
    pub(super) fn reflecting(
        &self,
        what: &'static str,
        parameters: usize,
        locals: Vec<Type>,
        returns: Type,
        found: mir::Expression,
    ) -> mir::FunctionId {
        let body = vec![mir::Statement::Return(Some(found))];
        let function = self.written(what, parameters, locals, returns, body);
        self.keep_reflection(what.to_owned(), function);

        function
    }
}

/// What the class named by the text in `held` gives, of `arms` by class value, or `none`. It halves the arms at each
/// comparison, so it compares no more texts than the logarithm of the classes.
pub(super) fn by_text(
    mut arms: Vec<(Vec<u8>, mir::Expression)>,
    held: mir::Local,
    none: &mir::Expression,
) -> mir::Expression {
    arms.sort_by(|(first, _), (second, _)| first.cmp(second));
    halved(arms, held, none)
}

pub(super) fn halved(
    mut arms: Vec<(Vec<u8>, mir::Expression)>,
    held: mir::Local,
    none: &mir::Expression,
) -> mir::Expression {
    let compared = |operator, text: &[u8]| {
        let named = Box::new(mir::Expression::Text(text.to_vec()));

        Box::new(mir::Expression::Binary(operator, Type::Text, Box::new(mir::Expression::Local(held)), named))
    };
    if arms.len() > 2 {
        let upper = arms.split_off(arms.len() / 2);
        let middle = upper.first().map(|(text, _)| text.clone()).unwrap_or_default();
        let below = compared(mir::Binary::Less, &middle);
        let lower = Box::new(halved(arms, held, none));

        return mir::Expression::Conditional(below, lower, Box::new(halved(upper, held, none)));
    }

    arms.into_iter().fold(none.clone(), |found, (text, value)| {
        mir::Expression::Conditional(compared(mir::Binary::Equal, &text), Box::new(value), Box::new(found))
    })
}

pub(super) fn boxed_default(default: &Fallback) -> Option<mir::Expression> {
    let (kind, value) = match default {
        Fallback::Null => return Some(mir::Expression::Null(Type::Mixed)),
        // A case is an object of the program, which this default does not build.
        Fallback::Case(..)
        | Fallback::Static(..)
        | Fallback::Arithmetic(..)
        | Fallback::SelfConstant(_)
        | Fallback::Made(..) => return None,
        Fallback::Caller(_, declared) => return boxed_default(declared),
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
