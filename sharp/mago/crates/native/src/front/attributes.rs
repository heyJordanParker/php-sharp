//! `attributes<TAttribute>()` and `attributeData<TAttribute>()`: the attributes written on a class and on its members,
//! spec section 25. Each argument is a constant, so it is read where it is written and built where it is asked for.

use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::AttributeList;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::EnumCaseItem;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Literal;
use mago_syntax::cst::LocalIdentifier;
use mago_syntax::cst::PartialArgument;
use mago_syntax::cst::Property;
use mago_syntax::cst::Sequence;

use super::Body;
use super::CONSTRUCTOR;
use super::Concrete;
use super::Declared;
use super::Fallback;
use super::Front;
use super::Instance;
use super::Tables;
use super::Unsupported;
use super::any::any_shape;
use super::members::classes;
use super::members::thrown;
use super::reflect::by_text;
use super::type_of::type_text;
use super::variable_name;
use crate::fixed::FixedText;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

const DECLARED: &str = "declared";
const ATTRIBUTES: &str = "attributes";
const ATTRIBUTE_DATA: &str = "attributeData";

/// The attributes written on one declaration.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "llvm", derive(serde::Serialize, serde::Deserialize))]
pub(super) struct Attributed {
    /// The declaration as the library names it: `class`, `property`, `constant`, `method` or `parameter`.
    #[cfg_attr(feature = "llvm", serde(with = "crate::fixed::text"))]
    kind: FixedText,
    /// The member's name, or a parameter's method's, and empty for a class.
    name: Vec<u8>,
    /// A parameter's position, and 0 otherwise.
    index: i64,
    written: Vec<Written>,
}

/// One attribute, as written.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "llvm", derive(serde::Serialize, serde::Deserialize))]
struct Written {
    /// The attribute's class, by its whole name as it is written.
    class: Vec<u8>,
    /// Each argument, with its name where it has one.
    arguments: Vec<(Option<Vec<u8>>, Value)>,
}

#[derive(Debug, Clone)]
#[cfg_attr(feature = "llvm", derive(serde::Serialize, serde::Deserialize))]
enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(Vec<u8>),
    List(Vec<Value>),
    New(Box<Written>),
    /// The case or the constant of the class.
    Member(Vec<u8>, Vec<u8>),
    /// The class `typeof` names.
    Typeof(Vec<u8>),
    /// A value that is not compiled.
    Unread,
}

impl<'program> Front<'program, '_> {
    /// The attributes of `class` and of each member it declares.
    pub(super) fn declared_attributes(
        &self,
        class: &LocalIdentifier<'program>,
        attributes: &Sequence<'program, AttributeList<'program>>,
        members: &Sequence<'program, ClassLikeMember<'program>>,
    ) -> Vec<Attributed> {
        let mut found = Vec::new();
        self.note(&mut found, "class", b"", 0, attributes, &["", "type", "event"]);
        for member in members {
            match member {
                ClassLikeMember::Property(property) => {
                    let (lists, names): (_, Vec<_>) = match property {
                        Property::Plain(plain) => {
                            let names = plain.items.iter().map(|item| variable_name(item.variable().name));

                            (&plain.attribute_lists, names.collect())
                        }
                        Property::Hooked(hooked) => {
                            (&hooked.attribute_lists, vec![variable_name(hooked.item.variable().name)])
                        }
                        Property::Computed(computed) => {
                            (&computed.attribute_lists, vec![variable_name(computed.variable.name)])
                        }
                    };
                    for name in names {
                        self.note(&mut found, "property", &name, 0, lists, &["", "property", "field"]);
                    }
                }
                ClassLikeMember::Constant(constant) => {
                    for item in &constant.items {
                        let lists = &constant.attribute_lists;
                        self.note(&mut found, "constant", item.name.value, 0, lists, &["", "field"]);
                    }
                }
                ClassLikeMember::EnumCase(case) => {
                    let name = match &case.item {
                        EnumCaseItem::Unit(item) => item.name.value,
                        EnumCaseItem::Backed(item) => item.name.value,
                        EnumCaseItem::Data(item) => item.name.value,
                    };
                    self.note(&mut found, "constant", name, 0, &case.attribute_lists, &["", "field"]);
                }
                ClassLikeMember::Method(method) => {
                    let name = if method.name.value == class.value { CONSTRUCTOR } else { method.name.value };
                    self.note(&mut found, "method", name, 0, &method.attribute_lists, &["", "method"]);
                    for (index, parameter) in (0..).zip(&method.parameter_list.parameters) {
                        let lists = &parameter.attribute_lists;
                        self.note(&mut found, "parameter", name, index, lists, &["", "param"]);
                        if name == CONSTRUCTOR && (!parameter.modifiers.is_empty() || parameter.hooks.is_some()) {
                            let declared = variable_name(parameter.variable.name);
                            self.note(&mut found, "property", &declared, 0, lists, &["", "property", "field"]);
                        }
                    }
                }
                _ => {}
            }
        }

        found
    }

    /// Adds the declaration to `found`, where `lists` puts an attribute on one of its `targets`.
    fn note(
        &self,
        found: &mut Vec<Attributed>,
        kind: &'static str,
        name: &[u8],
        index: i64,
        lists: &Sequence<'program, AttributeList<'program>>,
        targets: &[&str],
    ) {
        let aimed = lists.iter().filter(|list| {
            let target = list.target.as_ref().map_or(&b""[..], |target| target.name.value);

            targets.iter().any(|named| named.as_bytes() == target)
        });
        let written: Vec<Written> = aimed
            .flat_map(|list| list.attributes.iter())
            .map(|attribute| {
                let arguments = attribute.argument_list.iter().flat_map(|list| list.arguments.iter());
                let arguments = arguments.map(|argument| match argument {
                    PartialArgument::Positional(argument) => (None, self.attribute_value(argument.value)),
                    PartialArgument::Named(argument) => {
                        (Some(argument.name.value.to_vec()), self.attribute_value(argument.value))
                    }
                    _ => (None, Value::Unread),
                });

                Written { class: self.checked.names().get(&attribute.name).to_vec(), arguments: arguments.collect() }
            })
            .collect();
        if !written.is_empty() {
            found.push(Attributed { kind, name: name.to_vec(), index, written });
        }
    }

    fn attribute_value(&self, value: &Expression<'program>) -> Value {
        match value.unparenthesized() {
            Expression::Literal(literal) => match literal {
                Literal::Null(_) => Value::Null,
                Literal::True(_) => Value::Bool(true),
                Literal::False(_) => Value::Bool(false),
                Literal::Integer(integer) => {
                    integer.value.and_then(|value| i64::try_from(value).ok()).map_or(Value::Unread, Value::Int)
                }
                Literal::Float(float) => Value::Float(float.value.into_inner()),
                Literal::String(text) => text.value.map_or(Value::Unread, |value| Value::Text(value.to_vec())),
            },
            Expression::Array(array) => {
                let elements = array.elements.iter().map(|element| match element {
                    ArrayElement::Value(element) => self.attribute_value(element.value),
                    _ => Value::Unread,
                });

                Value::List(elements.collect())
            }
            Expression::Instantiation(instantiation) => {
                let Expression::ConstantAccess(class) = instantiation.class else {
                    return Value::Unread;
                };
                if instantiation.constructor.is_some() || instantiation.initializer.is_some() {
                    return Value::Unread;
                }
                let arguments = instantiation.argument_list.iter().flat_map(|list| list.arguments.iter());
                let arguments = arguments.map(|argument| match argument {
                    Argument::Positional(argument) => (None, self.attribute_value(argument.value)),
                    Argument::Named(argument) => {
                        (Some(argument.name.value.to_vec()), self.attribute_value(argument.value))
                    }
                });
                let class = self.checked.names().get(&class.name).to_vec();

                Value::New(Box::new(Written { class, arguments: arguments.collect() }))
            }
            Expression::Access(Access::Property(access)) => {
                let (Expression::ConstantAccess(class), ClassLikeMemberSelector::Identifier(name)) =
                    (access.object, &access.property)
                else {
                    return Value::Unread;
                };
                let class = self.checked.names().get(&class.name).to_ascii_lowercase();

                Value::Member(class, name.value.to_vec())
            }
            Expression::TypeOf(type_of) => match &type_of.r#type {
                Hint::Identifier(name) => Value::Typeof(self.checked.names().get(name).to_vec()),
                hint => self.hint_text(hint).map_or(Value::Unread, Value::Typeof),
            },
            _ => Value::Unread,
        }
    }

    /// What `ClassMembers.declared` gives: the class value of `object` where it names a class the program declares, and
    /// null otherwise.
    pub(super) fn declared_class(
        &self,
        body: &mut Body<'_>,
        object: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let value = self.expression(body, object)?;
        let function = match body.tables.reflection(DECLARED) {
            Some(function) => function,
            None => {
                let held = mir::Local(0);
                let arms =
                    classes(body.tables).into_iter().map(|(_, text)| (text, mir::Expression::Local(held))).collect();
                let found = by_text(arms, held, &mir::Expression::Null(Type::Text));

                body.tables.reflecting(DECLARED, 1, vec![Type::Text], Type::Text, found)
            }
        };

        Ok(mir::Expression::Call(function, vec![value]))
    }

    /// What `Internal.attributes` and `Internal.attributeData` give: the attributes of the class `wanted` names, or of
    /// one that extends or implements it, on the declaration the other values name.
    pub(super) fn attributes_read(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        data: bool,
        read: [&Expression<'program>; 5],
    ) -> Result<mir::Expression, Unsupported> {
        let mut values = Vec::new();
        for value in read {
            values.push(self.expression(body, value)?);
        }
        let what = if data { ATTRIBUTE_DATA } else { ATTRIBUTES };
        let function = match body.tables.reflection(what) {
            Some(function) => function,
            None => self.attributes_function(body.tables, expression, data)?,
        };

        Ok(mir::Expression::Call(function, values))
    }

    fn attributes_function(
        &self,
        tables: &Tables,
        node: &Expression<'program>,
        data: bool,
    ) -> Result<mir::FunctionId, Unsupported> {
        let [held, kind, name, index, wanted] = [0, 1, 2, 3, 4].map(mir::Local);
        let gives = Type::List(Element::Counted);
        let empty = mir::Expression::List(Element::Counted, Vec::new());
        let built = if data {
            let built = Instance { class: b"sharp\\attributedata".to_vec(), arguments: Vec::new() };
            let class = self.info(tables, &built);
            let constructor = self.method_of(tables, &built, CONSTRUCTOR, Vec::new());
            let (Some(class), Some(constructor)) = (class, constructor) else {
                return self.refuse(node, "`attributeData` without the class it gives");
            };

            Some((class.id, constructor.id))
        } else {
            None
        };
        let same = |local: mir::Local, text: &[u8]| {
            let named = Box::new(mir::Expression::Text(text.to_vec()));

            mir::Expression::Binary(mir::Binary::Equal, Type::Text, Box::new(mir::Expression::Local(local)), named)
        };
        let mut arms = Vec::new();
        for (instance, text) in classes(tables) {
            let Some(declared) =
                tables.templates.get(&instance.class).or_else(|| tables.interfaces.get(&instance.class))
            else {
                continue;
            };
            let mut found = empty.clone();
            for attributed in &declared.attributes {
                // Each class any of these attributes is, with those of them that are.
                let mut answers: Vec<(Vec<u8>, Vec<&Written>)> = Vec::new();
                for written in &attributed.written {
                    for answer in answers_to(tables, &written.class) {
                        match answers.iter_mut().find(|(held, _)| *held == answer) {
                            Some((_, matching)) => matching.push(written),
                            None => answers.push((answer, vec![written])),
                        }
                    }
                }
                let answers = answers.into_iter().map(|(answer, matching)| {
                    let values = matching.iter().map(|written| match built {
                        Some((class, constructor)) => {
                            let any = Concrete::Value(Type::Mixed);
                            let arguments = self.arguments_of(tables, written)?.into_iter();
                            let arguments = arguments.map(|(argument, _)| self.value(tables, argument, &any));
                            let arguments = arguments.collect::<Option<Vec<_>>>()?;
                            let values = vec![
                                mir::Expression::Text(class_text(tables, &written.class)),
                                mir::Expression::List(Element::Mixed, arguments),
                            ];

                            Some(mir::Expression::New(class, constructor, values))
                        }
                        None => self.made(tables, written),
                    });
                    let values = values.collect::<Option<Vec<_>>>();
                    let unread = || thrown("An attribute of this declaration is not compiled yet.", gives);

                    (answer, values.map_or_else(unread, |list| mir::Expression::List(Element::Counted, list)))
                });
                let listed = by_text(answers.collect(), wanted, &empty);
                let at = mir::Expression::Binary(
                    mir::Binary::Equal,
                    Type::Int,
                    Box::new(mir::Expression::Local(index)),
                    Box::new(mir::Expression::Int(attributed.index)),
                );
                let named = mir::Expression::And(
                    Box::new(same(kind, attributed.kind.as_bytes())),
                    Box::new(mir::Expression::And(Box::new(same(name, &attributed.name)), Box::new(at))),
                );
                found = mir::Expression::Conditional(Box::new(named), Box::new(listed), Box::new(found));
            }
            arms.push((text, found));
        }
        let found = by_text(arms, held, &empty);
        let locals = vec![Type::Text, Type::Text, Type::Text, Type::Int, Type::Text];
        let what = if data { ATTRIBUTE_DATA } else { ATTRIBUTES };

        Ok(tables.reflecting(what, 5, locals, gives, found))
    }

    /// The value of each parameter of the constructor `written` calls, in parameter order, each with the parameter's
    /// type. None where a value is not compiled.
    fn arguments_of(&self, tables: &Tables, written: &Written) -> Option<Vec<(Value, Concrete)>> {
        let built = Instance { class: written.class.to_ascii_lowercase(), arguments: Vec::new() };
        let declared = tables.templates.get(&built.class).filter(|declared| declared.type_parameters.is_empty())?;
        let constructor = self.method_of(tables, &built, CONSTRUCTOR, Vec::new())?;
        let parameters = declared.reflected.as_ref().map_or(&[][..], |reflected| reflected.parameters.as_slice());
        if parameters.len() != constructor.parameters.len()
            || constructor.variadic.is_some()
            || written.arguments.len() > parameters.len()
        {
            return None;
        }
        let mut values = Vec::new();
        for (position, parameter) in parameters.iter().enumerate() {
            let given = written.arguments.iter().enumerate().find(|(at, (name, _))| match name {
                Some(name) => *name == parameter.name,
                None => *at == position,
            });
            let value = match given {
                Some((_, (_, value))) => value.clone(),
                None => fallback(parameter.default.as_ref()?)?,
            };
            values.push((value, parameter.written.with(&[])?));
        }

        Some(values)
    }

    /// The default of a parameter of the type `taken`.
    pub(super) fn defaulted(&self, tables: &Tables, default: &Fallback, taken: &Concrete) -> Option<mir::Expression> {
        self.value(tables, fallback(default)?, taken)
    }

    /// The object `written` builds.
    fn made(&self, tables: &Tables, written: &Written) -> Option<mir::Expression> {
        let built = Instance { class: written.class.to_ascii_lowercase(), arguments: Vec::new() };
        let arguments = self.arguments_of(tables, written)?;
        let class = self.info(tables, &built)?;
        let constructor = self.method_of(tables, &built, CONSTRUCTOR, Vec::new())?;
        let values = arguments.into_iter().map(|(value, taken)| self.value(tables, value, &taken));

        Some(mir::Expression::New(class.id, constructor.id, values.collect::<Option<_>>()?))
    }

    /// The value as one of the type `wanted`.
    fn value(&self, tables: &Tables, value: Value, taken: &Concrete) -> Option<mir::Expression> {
        let wanted = taken.kind();
        let (found, kind) = match value {
            Value::Null => return Some(mir::Expression::Null(wanted)),
            Value::Bool(value) => (mir::Expression::Bool(value), Type::Bool),
            Value::Int(value) if wanted == Type::Float => (mir::Expression::Float(value as f64), Type::Float),
            Value::Int(value) => (mir::Expression::Int(value), Type::Int),
            Value::Float(value) => (mir::Expression::Float(value), Type::Float),
            Value::Text(value) | Value::Typeof(value) if wanted == Type::Text => {
                return Some(mir::Expression::Text(value));
            }
            Value::Text(value) => (mir::Expression::Text(value), Type::Text),
            Value::Typeof(value) => (mir::Expression::Text(class_text(tables, &value)), Type::Text),
            Value::New(written) => (self.made(tables, &written)?, Type::Object),
            Value::Member(class, name) => {
                let built = Instance { class, arguments: Vec::new() };
                let declared = tables.templates.get(&built.class)?;
                let case = declared.cases.iter().position(|(held, _)| *held == name)?;

                (mir::Expression::Case(self.info(tables, &built)?.id, case), Type::Object)
            }
            Value::List(values) => {
                // A list where any value goes is the array PHP reads it as.
                let any = Concrete::Value(Type::Mixed);
                let element = match taken {
                    Concrete::List(element) => element.as_ref(),
                    Concrete::Value(Type::Mixed) => &any,
                    _ => return None,
                };
                let values = values.into_iter().map(|value| self.value(tables, value, element));
                if matches!(element, Concrete::Nullable(_)) {
                    return None;
                }
                let list = mir::Expression::List(element.kind().element(), values.collect::<Option<_>>()?);
                if wanted != Type::Mixed {
                    return Some(list);
                }
                let shape = any_shape(&Concrete::List(Box::new(any.clone())))?;

                return Some(mir::Expression::Collected(shape, Box::new(list)));
            }
            Value::Unread => return None,
        };
        if wanted == Type::Mixed {
            return Some(mir::Expression::Boxed(kind, Box::new(found)));
        }
        if wanted == kind.maybe() && wanted != kind {
            return Some(mir::Expression::Some(Box::new(found)));
        }

        (wanted == kind).then_some(found)
    }
}

fn fallback(default: &Fallback) -> Option<Value> {
    Some(match default {
        Fallback::Null => Value::Null,
        Fallback::Bool(value) => Value::Bool(*value),
        Fallback::Int(value) => Value::Int(*value),
        Fallback::Float(value) => Value::Float(*value),
        Fallback::Text(value) => Value::Text(value.clone()),
        Fallback::EmptyList => Value::List(Vec::new()),
        Fallback::Case(class, case) => Value::Member(class.clone(), case.clone()),
        // An attribute's argument is a constant, which no default that runs code is.
        Fallback::Static(..) | Fallback::Arithmetic(..) | Fallback::SelfConstant(_) => return None,
        Fallback::Made(..) => Value::Unread,
        Fallback::Caller(_, declared) => return fallback(declared),
    })
}

/// The text of the class value of the class named `class`, from any spelling of it.
fn class_text(tables: &Tables, class: &[u8]) -> Vec<u8> {
    let key = class.to_ascii_lowercase();
    let known = tables.templates.contains_key(&key) || tables.interfaces.contains_key(&key);
    let found = Concrete::Object(Instance { class: key, arguments: Vec::new() });
    let text = known.then(|| type_text(&tables.templates, &tables.interfaces, &found)).flatten();

    text.unwrap_or_else(|| class.to_vec())
}

/// The text of each class value an attribute of the class `class` answers to: its own, those of the classes it extends
/// and implements, and `Object`.
pub(super) fn answers_to(tables: &Tables, class: &[u8]) -> Vec<Vec<u8>> {
    let mut answers = vec![class_text(tables, class), b"Object".to_vec()];
    let mut waiting = vec![class.to_ascii_lowercase()];
    let declaration =
        |key: &[u8]| -> Option<&Declared> { tables.templates.get(key).or_else(|| tables.interfaces.get(key)) };
    while let Some(declared) = waiting.pop().and_then(|key| declaration(&key)) {
        let above = declared.base.iter().chain(declared.implements.iter().map(|(key, _)| key));
        for key in above {
            let text = class_text(tables, key);
            if !answers.contains(&text) {
                answers.push(text);
                waiting.push(key.clone());
            }
        }
    }

    answers
}
