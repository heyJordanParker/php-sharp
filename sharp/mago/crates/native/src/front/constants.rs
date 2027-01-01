//! `Class<T>.constants()` and `Constant.value()`: the constants a class declares and inherits, spec section 25.

use std::sync::PoisonError;

use super::any::any_shape;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::ModifierSequenceExt;
use mago_syntax::cst::Node;
use mago_syntax::cst::Sequence;

use super::Body;
use super::CONSTRUCTOR;
use super::Concrete;
use super::Declared;
use super::Front;
use super::Instance;
use super::Tables;
use super::Unsupported;
use super::Written;
use super::members::classes;
use super::members::declared_text;
use super::members::thrown;
use super::ordering::bare;
use super::reflect::by_text;
use super::type_of::type_text;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

use crate::walk::Node as Part;
use crate::walk::each_in;

const CONSTANTS: &str = "constants";
const VALUE: &str = "constantValue";

/// A constant a class or an interface declares.
#[derive(Debug, Clone)]
pub(super) struct Constant {
    name: Vec<u8>,
    /// The text of the class value of its type, `Any?` for one declared without a type, where the checker keeps it.
    spelled: Option<Vec<u8>>,
    /// The type it is written with, none for one that is not compiled.
    written: Option<Written>,
    /// What `value()` gives: none for a value that is not compiled, and for a constant not everyone reads.
    value: Option<(Type, Value)>,
}

#[derive(Debug, Clone)]
enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(Vec<u8>),
    List(Vec<Value>),
    Map(Vec<(Value, Value)>),
    /// A private or a protected constant of a file that calls no `value()`, so every caller is refused: the word for
    /// which it is.
    Hidden(&'static str),
}

impl Constant {
    /// A new `List` or `Map` of what a constant every caller reads holds, and its type.
    pub(super) fn held(&self, name: &[u8]) -> Option<(Type, mir::Expression)> {
        let (_, value @ (Value::List(_) | Value::Map(_))) = self.value.as_ref()? else {
            return None;
        };

        (self.name == name).then(|| {
            let written = self.written.as_ref()?.with(&[])?;

            Some((written.kind(), collection(&written, value)?))
        })?
    }
}

impl Tables {
    /// The collection that the constant of the class is, which its first read makes and each one after it shares.
    ///
    /// A list of numbers or texts is part of the executable, so each read writes that one.
    pub(super) fn held_once(&self, class: &[u8], name: &[u8], kind: Type, value: mir::Expression) -> mir::Expression {
        let is_plain = |value: &mir::Expression| {
            let value = bare(value);

            matches!(value, mir::Expression::Int(_) | mir::Expression::Float(_) | mir::Expression::Bool(_))
                || matches!(value, mir::Expression::Text(_))
        };
        let (mut is_one, mut reads) = (false, false);
        if let mir::Expression::List(_, values) = bare(&value) {
            is_one = values.iter().all(is_plain);
        }
        each_in(&[mir::Statement::Evaluate(value.clone())], &mut |node| {
            reads |= matches!(node, Part::Expression(mir::Expression::Local(_)));
        });
        if is_one || reads {
            return value;
        }
        let constant = format!("{}::{}", String::from_utf8_lossy(class).to_lowercase(), String::from_utf8_lossy(name));
        if let Some(function) = self.reflection(&constant) {
            return mir::Expression::Call(function, Vec::new());
        }
        let holder = self.add_class(constant.as_bytes(), vec![kind], None);
        self.added.lock().unwrap_or_else(PoisonError::into_inner).classes[holder.0 - self.layouts.len()].cases =
            vec![Vec::new()];
        let object = || Box::new(mir::Expression::Statics(holder));
        let (made, read) = (mir::Local(0), || mir::Expression::Field(object(), holder, 0));
        // Threads that run at once each make one, because only one of them could write it.
        let alone = mir::Expression::Runtime("sharp_parallel_running", Type::Bool, Vec::new());
        let held = mir::Expression::SetField(object(), holder, 0, Box::new(mir::Expression::Local(made)));
        let body = vec![
            mir::Statement::If {
                condition: mir::Expression::IsNull(Box::new(read())),
                then: vec![
                    mir::Statement::Set(made, value),
                    mir::Statement::If {
                        condition: mir::Expression::Unary(mir::Unary::Not, Box::new(alone)),
                        then: vec![mir::Statement::Evaluate(held)],
                        otherwise: Vec::new(),
                    },
                    mir::Statement::Return(Some(mir::Expression::Local(made))),
                ],
                otherwise: Vec::new(),
            },
            mir::Statement::Return(Some(read())),
        ];
        let function = self.written("constant", 0, vec![kind], kind, body);
        self.keep_reflection(constant, function);

        mir::Expression::Call(function, Vec::new())
    }
}

impl<'program> Front<'program, '_> {
    /// The constants `members` declare, in the order they declare them.
    pub(super) fn declared_constants(&self, members: &Sequence<'program, ClassLikeMember<'program>>) -> Vec<Constant> {
        let constants = members.iter().filter_map(|member| match member {
            ClassLikeMember::Constant(constant) => Some(constant),
            _ => None,
        });
        // Only its class and those that extend it reach one, so no call of `value()` here means every caller is refused.
        let reads = !Node::Program(self.checked.program())
            .filter_map(|node| match node {
                Node::MethodCall(call) if call.argument_list.arguments.is_empty() => match &call.method {
                    ClassLikeMemberSelector::Identifier(name) if name.value == b"value" => Some(()),
                    _ => None,
                },
                _ => None,
            })
            .is_empty();
        let declared = constants.flat_map(|constant| {
            let spelled = match &constant.hint {
                Some(hint) => self.hint_text(hint),
                None => Some(b"Any?".to_vec()),
            };
            let written = constant.hint.as_ref().and_then(|hint| self.written(hint, &[]).ok());
            // Who calls `value()` is not known here, so only a constant every caller reads has its value.
            let read = !constant.modifiers.contains_private() && !constant.modifiers.contains_protected();
            let hidden = if constant.modifiers.contains_private() { "private" } else { "protected" };
            let refused = !read && !reads;
            constant.items.iter().map(move |item| Constant {
                name: item.name.value.to_vec(),
                spelled: spelled.clone(),
                written: written.clone(),
                value: if refused {
                    Some((Type::Mixed, Value::Hidden(hidden)))
                } else {
                    read.then(|| literal(item.value)).flatten()
                },
            })
        });

        declared.collect()
    }

    /// The `Constant`s of the class or interface the value of `object` names.
    pub(super) fn constant_list(
        &self,
        body: &mut Body<'_>,
        object: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let value = self.expression(body, object)?;
        let function = match body.tables.reflection(CONSTANTS) {
            Some(function) => function,
            None => self.constants_function(body.tables, object)?,
        };

        Ok(mir::Expression::Call(function, vec![value]))
    }

    /// What `Internal.constant` gives: the value of the constant `name` the class `declaring` declares.
    pub(super) fn constant_value(
        &self,
        body: &mut Body<'_>,
        declaring: &Expression<'program>,
        name: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let arguments = vec![self.expression(body, declaring)?, self.expression(body, name)?];
        let function = match body.tables.reflection(VALUE) {
            Some(function) => function,
            None => value_function(body.tables),
        };

        Ok(mir::Expression::Call(function, arguments))
    }

    fn constants_function(
        &self,
        tables: &Tables,
        object: &Expression<'program>,
    ) -> Result<mir::FunctionId, Unsupported> {
        let built = Instance { class: b"sharp\\constant".to_vec(), arguments: Vec::new() };
        let class = self.info(tables, &built);
        let constructor = self.method_of(tables, &built, CONSTRUCTOR, Vec::new());
        let (Some(class), Some(constructor)) = (class, constructor) else {
            return self.refuse(object, "`constants()` without the class it gives");
        };
        let unread = || thrown("`constants()` of this class is not compiled yet.", Type::List(Element::Counted));
        let mut arms = Vec::new();
        for (instance, text) in classes(tables) {
            let Some(declared) = declaration(tables, &instance.class) else {
                continue;
            };
            let constants = listed(tables, declared).into_iter().map(|(declaring, constant)| {
                let declaring = Concrete::Object(Instance { class: declaring.to_vec(), arguments: Vec::new() });
                let declaring = type_text(&tables.templates, &tables.interfaces, &declaring)?;
                // A constant's type names no type parameter.
                let read = || declared_text(tables, &constant.written.as_ref()?.with(&[])?);
                let kind = constant.spelled.clone().or_else(read)?;
                let values = vec![
                    mir::Expression::Text(declaring),
                    mir::Expression::Text(constant.name.clone()),
                    mir::Expression::Text(kind),
                ];

                Some(mir::Expression::New(class.id, constructor.id, values))
            });
            let constants = constants.collect::<Option<Vec<_>>>();
            arms.push((text, constants.map_or_else(unread, |list| mir::Expression::List(Element::Counted, list))));
        }
        let none = mir::Expression::List(Element::Counted, Vec::new());
        let found = by_text(arms, mir::Local(0), &none);

        Ok(tables.reflecting(CONSTANTS, 1, vec![Type::Text], Type::List(Element::Counted), found))
    }
}

fn value_function(tables: &Tables) -> mir::FunctionId {
    let [held, name] = [0, 1].map(mir::Local);
    let unread = || thrown("`value()` of this constant is not compiled yet.", Type::Mixed);
    let mut arms = Vec::new();
    for (instance, text) in classes(tables) {
        let Some(declared) = declaration(tables, &instance.class) else {
            continue;
        };
        let extended = tables.templates.values().any(|other| other.base.as_ref() == Some(&declared.key));
        let related = declared.base.is_some() || extended;
        let values = declared.reflected_constants.iter().map(|constant| {
            let value = constant.value.as_ref().and_then(|(kind, value)| match value {
                // A class above or below this one may reach its protected constant from a file of its own.
                Value::Hidden("protected") if related => None,
                Value::Hidden(hidden) => {
                    let message = format!("Cannot access {hidden} constant ");
                    let message = [message.as_bytes(), &text, b"::", &constant.name].concat();
                    let message = Box::new(mir::Expression::Text(message));
                    let error = mir::Expression::Exception(mir::Exception::Error, message);

                    Some(mir::Expression::Throw(Box::new(error), Type::Mixed))
                }
                Value::List(_) | Value::Map(_) => {
                    let written = constant.written.as_ref()?.with(&[])?;
                    let held = collection(&written, value)?;

                    Some(mir::Expression::Collected(any_shape(&written)?, Box::new(held)))
                }
                value => Some(mir::Expression::Boxed(*kind, Box::new(scalar(value)?))),
            });

            (constant.name.clone(), value.unwrap_or_else(unread))
        });
        let values = values.collect();
        arms.push((text, by_text(values, name, &unread())));
    }
    let found = by_text(arms, held, &unread());

    tables.reflecting(VALUE, 2, vec![Type::Text, Type::Text], Type::Mixed, found)
}

fn declaration<'tables>(tables: &'tables Tables, key: &[u8]) -> Option<&'tables Declared> {
    tables.templates.get(key).or_else(|| tables.interfaces.get(key))
}

/// The constants of `declared`, its own first and then those of the class it extends and the interfaces it names, each
/// with the key of the class that declares it.
fn listed<'tables>(tables: &'tables Tables, declared: &'tables Declared) -> Vec<(&'tables [u8], &'tables Constant)> {
    let mut constants: Vec<(&[u8], &Constant)> = Vec::new();
    let mut waiting = vec![declared];
    let mut at = 0;
    while let Some(class) = waiting.get(at).copied() {
        at += 1;
        for constant in &class.reflected_constants {
            if !constants.iter().any(|(_, held)| held.name == constant.name) {
                constants.push((class.key.as_slice(), constant));
            }
        }
        let extended = class.base.iter().map(Vec::as_slice);
        let named = class.implements.iter().map(|(key, _)| key.as_slice());
        waiting.extend(extended.chain(named).filter_map(|key| declaration(tables, key)));
    }

    constants
}

fn scalar(value: &Value) -> Option<mir::Expression> {
    Some(match value {
        Value::Bool(value) => mir::Expression::Bool(*value),
        Value::Int(value) => mir::Expression::Int(*value),
        Value::Float(value) => mir::Expression::Float(*value),
        Value::Text(value) => mir::Expression::Text(value.clone()),
        Value::List(_) | Value::Map(_) | Value::Hidden(_) => return None,
    })
}

/// The `List` or `Map` of built-in values that `value` writes, held as the type `written` says.
fn collection(written: &Concrete, value: &Value) -> Option<mir::Expression> {
    let built_in = |kind: &Concrete| matches!(kind, Concrete::Value(Type::Int | Type::Bool | Type::Text));
    match (written, value) {
        (Concrete::List(element), Value::List(values)) if built_in(element) => {
            let values = values.iter().map(scalar).collect::<Option<Vec<_>>>()?;

            Some(mir::Expression::List(element.kind().element(), values))
        }
        (Concrete::Map(key, held), Value::Map(entries)) if built_in(key) && built_in(held) => {
            let entry = |(key, value): &(Value, Value)| Some((scalar(key)?, Some(scalar(value)?)));
            let entries = entries.iter().map(entry).collect::<Option<Vec<_>>>()?;

            Some(mir::Expression::Table { key: key.kind(), values: held.kind().element(), entries })
        }
        _ => None,
    }
}

fn literal(value: &Expression<'_>) -> Option<(Type, Value)> {
    if let Expression::Array(array) = value {
        let element = |value: &Expression<'_>| literal(value).map(|(_, value)| value);
        let keyed = matches!(array.elements.iter().next(), Some(ArrayElement::KeyValue(_)));
        let found = if keyed {
            let entry = |found: &ArrayElement<'_>| match found {
                ArrayElement::KeyValue(found) => Some((element(found.key)?, element(found.value)?)),
                _ => None,
            };
            Value::Map(array.elements.iter().map(entry).collect::<Option<Vec<_>>>()?)
        } else {
            let item = |found: &ArrayElement<'_>| match found {
                ArrayElement::Value(found) => element(found.value),
                _ => None,
            };
            Value::List(array.elements.iter().map(item).collect::<Option<Vec<_>>>()?)
        };

        return Some((Type::Mixed, found));
    }
    let Expression::Literal(literal) = value else {
        return None;
    };

    match literal {
        Literal::True(_) => Some((Type::Bool, Value::Bool(true))),
        Literal::False(_) => Some((Type::Bool, Value::Bool(false))),
        Literal::Integer(integer) => Some((Type::Int, Value::Int(i64::try_from(integer.value?).ok()?))),
        Literal::Float(float) => Some((Type::Float, Value::Float(float.value.into_inner()))),
        Literal::String(string) => Some((Type::Text, Value::Text(string.value?.to_vec()))),
        Literal::Null(_) => None,
    }
}
