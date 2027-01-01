//! `Json.parse<T>` straight from the text into the objects and lists of a `T`, spec section 22.
//!
//! Each type has one function, which asks the runtime's reader for one piece of the text after the other. A text that is
//! not written as the type, or that is no JSON, gives nothing here, and the program then reads it as a value of any type
//! and names each problem with it, as [`super::parse`] does. So a type is read this way only where nothing of the
//! program runs for it, because the second read would run it again.

use mago_word::word;

use super::Body;
use super::CONSTRUCTOR;
use super::Concrete;
use super::Declared;
use super::Fallback;
use super::Front;
use super::Instance;
use super::Kind;
use super::SETS;
use super::Signature;
use super::Tables;
use super::WILL_SETS;
use super::parse::variants;
use crate::mir;
use crate::mir::Type;

/// The parameter of a function here: the address of the reader.
const READER: mir::Local = mir::Local(0);

/// What the runtime's `sharp_typed_field` gives where the reader failed. It gives -1 after the last member.
const FAILED: i64 = -2;

struct Written {
    locals: Vec<Type>,
    body: Vec<mir::Statement>,
}

impl Written {
    fn local(&mut self, kind: Type) -> mir::Local {
        self.locals.push(kind);

        mir::Local(self.locals.len() - 1)
    }
}

fn local(held: mir::Local) -> mir::Expression {
    mir::Expression::Local(held)
}

fn number(written: i64) -> mir::Expression {
    mir::Expression::Int(written)
}

/// What the reader answers to a question that takes nothing else.
fn asked(symbol: &'static str, gives: Type) -> mir::Expression {
    mir::Expression::Runtime(symbol, gives, vec![local(READER)])
}

fn not(value: mir::Expression) -> mir::Expression {
    mir::Expression::Unary(mir::Unary::Not, Box::new(value))
}

fn equal(kind: Type, left: mir::Expression, right: mir::Expression) -> mir::Expression {
    mir::Expression::Binary(mir::Binary::Equal, kind, Box::new(left), Box::new(right))
}

fn when(condition: mir::Expression, then: Vec<mir::Statement>) -> mir::Statement {
    mir::Statement::If { condition, then, otherwise: Vec::new() }
}

fn give(value: mir::Expression) -> mir::Statement {
    mir::Statement::Return(Some(value))
}

/// The first turn of a loop, which `first` says and each turn ends.
fn turns(first: mir::Local, condition: mir::Expression, body: Vec<mir::Statement>) -> [mir::Statement; 2] {
    let later = mir::Statement::Set(first, mir::Expression::Bool(false));

    [
        mir::Statement::Set(first, mir::Expression::Bool(true)),
        mir::Statement::Loop { condition, body, step: vec![later], test_first: true },
    ]
}

/// The names of an object's fields as the runtime's `sharp_typed_field` reads them, or none where they are too long.
#[expect(clippy::little_endian_bytes, reason = "the runtime reads the low byte of each first")]
fn names_of<'name>(names: impl ExactSizeIterator<Item = &'name [u8]>) -> Option<Vec<u8>> {
    let mut places = u16::try_from(names.len()).ok()?.to_le_bytes().to_vec();
    let start = 2 + names.len() * 4;
    let mut held = Vec::new();
    for name in names {
        places.extend(u16::try_from(start + held.len()).ok()?.to_le_bytes());
        places.extend(u16::try_from(name.len() + 1).ok()?.to_le_bytes());
        held.extend_from_slice(name);
        held.push(b'"');
    }
    places.append(&mut held);

    Some(places)
}

/// Whether a parameter's default is a value alone, for which nothing of the program runs.
fn is_value(default: &Fallback) -> bool {
    matches!(
        default,
        Fallback::Null
            | Fallback::Bool(_)
            | Fallback::Int(_)
            | Fallback::Float(_)
            | Fallback::Text(_)
            | Fallback::EmptyList
            | Fallback::Case(..)
    )
}

impl Front<'_, '_> {
    /// What `Json.parse<T>`, whose parameter is the first local of `body`, runs first: it reads the text as the type and
    /// returns the `Ok` of it, or goes on where that does not fit. It is nothing for a type that is not read this way.
    pub(super) fn typed_first(&self, body: &mut Body<'_>, signature: &Signature) -> Vec<mir::Statement> {
        let tables = body.tables;
        let read = signature.arguments.last().map(|(_, read)| read.clone());
        // Nothing is what a pointer that is null says, so a number and a value of any type are read the other way.
        let is_pointer = |read: &Concrete| matches!(read, Concrete::List(_) | Concrete::Map(..) | Concrete::Object(_));
        let Some(read) = read.filter(is_pointer).filter(|_| signature.parameters.as_slice() == [Type::Text]) else {
            return Vec::new();
        };
        let error = Instance { class: b"sharp\\parseerror".to_vec(), arguments: Vec::new() };
        let arguments = vec![read.clone(), Concrete::Object(error)];
        let ok = Instance { class: b"sharp\\result\\ok".to_vec(), arguments };
        let ok = self
            .info(tables, &ok)
            .and_then(|info| Some((info.id, self.method_of(tables, &ok, CONSTRUCTOR, Vec::new())?.id)));
        let Some((ok, made)) = ok else {
            return Vec::new();
        };
        let Some(function) = self.typed_reader(tables, &read) else {
            return Vec::new();
        };
        let reader = body.temporary(Type::Int);
        let held = body.temporary(read.kind());
        let closed = body.temporary(Type::Bool);
        let open = mir::Expression::Runtime("sharp_typed_open", Type::Int, vec![local(mir::Local(0))]);
        let close = mir::Expression::Runtime("sharp_typed_close", Type::Bool, vec![local(reader)]);

        vec![
            mir::Statement::Set(reader, open),
            mir::Statement::Set(held, mir::Expression::Call(function, vec![local(reader)])),
            mir::Statement::Set(closed, close),
            when(local(closed), vec![give(mir::Expression::New(ok, made, vec![local(held)]))]),
        ]
    }

    /// The function that reads the type, or none where it is not read this way.
    fn typed_reader(&self, tables: &Tables, read: &Concrete) -> Option<mir::FunctionId> {
        let name = format!("typed {read:?}");
        if let Some(function) = tables.reflection(&name) {
            return Some(function);
        }
        // The number is kept before the body is written, so a class that holds its own kind reads itself.
        let function = tables.number_function();
        tables.keep_reflection(name, function);
        let mut written = Written { locals: vec![Type::Int], body: Vec::new() };
        let done = self.typed_into(tables, read, &mut written);
        if done.is_none() {
            let fail = mir::Statement::Evaluate(asked("sharp_typed_fail", Type::Bool));
            written.body = vec![fail, give(nothing(read.kind()))];
        }
        tables.write_reflection("typed", function, 1, written.locals, read.kind(), written.body);

        done.map(|()| function)
    }

    fn typed_into(&self, tables: &Tables, read: &Concrete, written: &mut Written) -> Option<()> {
        let value = match read {
            Concrete::Value(Type::Int) => asked("sharp_typed_int", Type::Int),
            Concrete::Value(Type::Float) => asked("sharp_typed_float", Type::Float),
            Concrete::Value(Type::Bool) => asked("sharp_typed_bool", Type::Bool),
            Concrete::Value(Type::Text) => asked("sharp_typed_text", Type::Text),
            Concrete::Value(Type::Mixed) => asked("sharp_typed_any", Type::Mixed),
            Concrete::Nullable(held) => {
                let kind = read.kind();
                let null = asked("sharp_typed_null", Type::Bool);
                written.body.push(when(null, vec![give(mir::Expression::Null(kind))]));
                let value = mir::Expression::Call(self.typed_reader(tables, held)?, vec![local(READER)]);
                match kind {
                    Type::MaybeInt | Type::MaybeFloat | Type::MaybeBool => mir::Expression::Some(Box::new(value)),
                    _ => value,
                }
            }
            Concrete::List(element) => match **element {
                Concrete::Value(Type::Int) => asked("sharp_typed_ints", read.kind()),
                Concrete::Value(Type::Float) => asked("sharp_typed_floats", read.kind()),
                Concrete::Value(Type::Text) => asked("sharp_typed_texts", read.kind()),
                _ => return self.typed_list(tables, element, written),
            },
            Concrete::Map(key, held) if key.kind() == Type::Text => {
                return self.typed_map(tables, read.kind(), held, written);
            }
            Concrete::Object(instance) => return self.typed_object(tables, instance, written),
            _ => return None,
        };
        written.body.push(give(value));

        Some(())
    }

    fn typed_list(&self, tables: &Tables, element: &Concrete, written: &mut Written) -> Option<()> {
        let held = element.kind();
        let function = self.typed_reader(tables, element)?;
        let kind = Type::List(held.element());
        let [out, first, item] = [kind, Type::Bool, held].map(|kind| written.local(kind));
        let failed = || when(asked("sharp_typed_failed", Type::Bool), vec![give(mir::Expression::Null(kind))]);
        // A list of a `T?` that is no pointer holds each as a value of any type.
        let kept = match held {
            Type::MaybeInt | Type::MaybeFloat | Type::MaybeBool => mir::Expression::Boxed(held, Box::new(local(item))),
            _ => local(item),
        };
        let more = mir::Expression::Runtime("sharp_typed_more", Type::Bool, vec![local(READER), local(first)]);
        let turn = vec![
            mir::Statement::Set(item, mir::Expression::Call(function, vec![local(READER)])),
            failed(),
            mir::Statement::Append(mir::Place::Local(out), kept),
        ];
        let start = asked("sharp_typed_list", Type::Bool);
        written.body.push(when(not(start), vec![give(mir::Expression::Null(kind))]));
        written.body.push(mir::Statement::Set(out, mir::Expression::List(held.element(), Vec::new())));
        written.body.extend(turns(first, more, turn));
        written.body.push(failed());
        written.body.push(give(local(out)));

        Some(())
    }

    fn typed_map(&self, tables: &Tables, kind: Type, value: &Concrete, written: &mut Written) -> Option<()> {
        let held = value.kind();
        let function = self.typed_reader(tables, value)?;
        let [out, first, key, item] = [kind, Type::Bool, Type::Text, held].map(|kind| written.local(kind));
        let failed = || when(asked("sharp_typed_failed", Type::Bool), vec![give(mir::Expression::Null(kind))]);
        let kept = match held {
            Type::MaybeInt | Type::MaybeFloat | Type::MaybeBool => mir::Expression::Boxed(held, Box::new(local(item))),
            _ => local(item),
        };
        let next = mir::Expression::Runtime("sharp_typed_key", Type::Text, vec![local(READER), local(first)]);
        let put = mir::Expression::Put(
            Box::new(mir::Place::Local(out)),
            Box::new(local(key)),
            Some(Box::new(kept)),
            Type::Text,
        );
        let turn = vec![
            mir::Statement::Set(item, mir::Expression::Call(function, vec![local(READER)])),
            failed(),
            mir::Statement::Evaluate(put),
            mir::Statement::Set(first, mir::Expression::Bool(false)),
            mir::Statement::Set(key, next.clone()),
        ];
        let empty = mir::Expression::Table { key: Type::Text, values: held.element(), entries: Vec::new() };
        let start = asked("sharp_typed_object", Type::Bool);
        written.body.push(when(not(start), vec![give(mir::Expression::Null(kind))]));
        written.body.push(mir::Statement::Set(out, empty));
        written.body.push(mir::Statement::Set(first, mir::Expression::Bool(true)));
        written.body.push(mir::Statement::Set(key, next));
        written.body.push(mir::Statement::Loop {
            condition: not(mir::Expression::IsNull(Box::new(local(key)))),
            body: turn,
            step: Vec::new(),
            test_first: true,
        });
        written.body.push(failed());
        written.body.push(give(local(out)));

        Some(())
    }

    fn typed_object(&self, tables: &Tables, instance: &Instance, written: &mut Written) -> Option<()> {
        let template = tables.templates.get(&instance.class)?;
        let declares = template.methods.iter().any(|method| method.name == b"parse" && method.is_static);
        if instance.class.starts_with(b"sharp\\security\\")
            || template.is_abstract
            || template.variant.is_some()
            || !variants(tables, &instance.class).is_empty()
        {
            return None;
        }
        if template.kind == Kind::Enum {
            return self.typed_case(tables, instance, template, written);
        }
        let written_name =
            template.name.iter().map(|byte| if *byte == b'.' { b'\\' } else { *byte }).collect::<Vec<_>>();
        let class = self.codebase.class_key(word(written_name.as_slice()));
        let checks = self.codebase.get_method(class, word(CONSTRUCTOR)).is_none_or(|taken| taken.condition.is_some());
        // Nothing but the fields it was given is written when an object of the class is made.
        let writes =
            template.methods.iter().any(|method| method.name.ends_with(SETS) || method.name.ends_with(WILL_SETS));
        let plain = !writes
            && (template.empty_constructor && !checks || !template.constructs)
            && !template.runs_initial_values
            && !template.impure_construction
            && template.base.is_none()
            && template.exception.is_none()
            && template.unions.is_empty();
        if declares || template.backed || !plain || !matches!(template.kind, Kind::Struct | Kind::Class) {
            return None;
        }

        self.typed_fields(tables, instance, template, written)
    }

    /// Reads the value of a backed enum, and gives its case.
    fn typed_case(
        &self,
        tables: &Tables,
        instance: &Instance,
        template: &Declared,
        written: &mut Written,
    ) -> Option<()> {
        let info = self.info(tables, instance)?;
        let kind = match template.cases.first()? {
            (_, Some(mir::CaseValue::Int(_))) => Type::Int,
            (_, Some(mir::CaseValue::Text(_))) => Type::Text,
            _ => return None,
        };
        let held = written.local(kind);
        let symbol = if kind == Type::Int { "sharp_typed_int" } else { "sharp_typed_text" };
        written.body.push(mir::Statement::Set(held, asked(symbol, kind)));
        let none = || give(mir::Expression::Null(Type::Object));
        written.body.push(when(asked("sharp_typed_failed", Type::Bool), vec![none()]));
        for (name, value) in &template.cases {
            let value = match value.as_ref()? {
                mir::CaseValue::Int(value) => number(*value),
                mir::CaseValue::Text(value) => mir::Expression::Text(value.clone()),
            };
            let case = mir::Expression::Case(info.id, *info.cases.get(name)?);
            written.body.push(when(equal(kind, local(held), value), vec![give(case)]));
        }
        written.body.push(mir::Statement::Evaluate(asked("sharp_typed_fail", Type::Bool)));
        written.body.push(none());

        Some(())
    }

    fn typed_fields(
        &self,
        tables: &Tables,
        instance: &Instance,
        template: &Declared,
        written: &mut Written,
    ) -> Option<()> {
        let Some(mir::Json::Object { tag: None, fields }) = &template.json else {
            return None;
        };
        let info = self.info(tables, instance)?;
        let signature = self.method_of(tables, instance, CONSTRUCTOR, Vec::new())?;
        let taken = template.reflected.as_ref().map(|reflected| reflected.parameters.as_slice()).unwrap_or_default();
        let constructor = template.methods.iter().find(|method| method.name == CONSTRUCTOR);
        let types = constructor.map(|constructor| constructor.parameters.as_slice()).unwrap_or_default();
        // A parameter that is no field is read the other way.
        if types.len() != taken.len() {
            return None;
        }
        let none = || give(mir::Expression::Null(Type::Object));
        let fail = || vec![mir::Statement::Evaluate(asked("sharp_typed_fail", Type::Bool)), none()];
        let mut arguments = vec![None; taken.len()];
        let (mut given, mut kept) = (Vec::new(), Vec::new());
        let mut arms = Vec::new();
        let mut after = Vec::new();
        let [first, next, field] = [Type::Bool, Type::Int, Type::Int].map(|kind| written.local(kind));
        for (place, mir::Member { key: _, held: name, omits_null, sealed }) in fields.iter().enumerate() {
            let position = taken.iter().position(|taken| taken.name == *name);
            let kind = match position {
                Some(position) => types.get(position),
                None => template.fields.iter().find(|(field, _)| field == name).map(|(_, kind)| kind),
            };
            let kind = kind?.with(&info.arguments)?;
            if !sealed.is_empty() {
                return None;
            }
            let reader = self.typed_reader(tables, &kind)?;
            let held = written.local(kind.kind());
            let has = written.local(Type::Bool);
            written.body.push(mir::Statement::Set(has, mir::Expression::Bool(false)));
            written.body.push(mir::Statement::Set(held, nothing(kind.kind())));
            let following = if place + 1 == fields.len() { 0 } else { place + 1 };
            let arm = vec![
                // The last of two members of one name counts, which the other way finds.
                when(local(has), fail()),
                mir::Statement::Set(held, mir::Expression::Call(reader, vec![local(READER)])),
                mir::Statement::Set(has, mir::Expression::Bool(true)),
                mir::Statement::Set(next, number(following as i64)),
            ];
            arms.push((place, arm));
            let nullable = *omits_null || matches!(kind, Concrete::Nullable(_) | Concrete::Value(Type::Mixed));
            let default = position.and_then(|position| taken.get(position)?.default.as_ref());
            let missing = match default {
                Some(default) if is_value(default) => {
                    vec![mir::Statement::Set(held, default.value(kind.kind(), &tables.classes)?)]
                }
                Some(_) => return None,
                // The object keeps the initial value of a field the text leaves out.
                None if position.is_none() && template.initialized.contains(name) => {
                    kept.push((info.fields.get(name.as_slice())?.0, has, held));
                    continue;
                }
                None if nullable => vec![mir::Statement::Set(held, mir::Expression::Null(kind.kind()))],
                None => fail(),
            };
            after.push(when(not(local(has)), missing));
            match position {
                Some(position) => *arguments.get_mut(position)? = Some(local(held)),
                None => given.push((info.fields.get(name.as_slice())?.0, local(held))),
            }
        }
        let arguments = arguments.into_iter().collect::<Option<Vec<_>>>()?;
        let names = names_of(fields.iter().map(|member| member.key.as_slice()))?;
        let member = || {
            let given = vec![local(READER), mir::Expression::Text(names.clone()), local(first), local(next)];

            mir::Statement::Set(field, mir::Expression::Runtime("sharp_typed_field", Type::Int, given))
        };
        // The arms are asked in turn, from the last, which each one before it takes in as what it does otherwise.
        let chosen = arms.into_iter().rev().fold(Vec::new(), |otherwise, (place, then)| {
            vec![mir::Statement::If {
                condition: equal(Type::Int, local(field), number(place as i64)),
                then,
                otherwise,
            }]
        });
        let start = asked("sharp_typed_object", Type::Bool);
        written.body.push(when(not(start), vec![none()]));
        written.body.push(mir::Statement::Set(first, mir::Expression::Bool(true)));
        written.body.push(mir::Statement::Set(next, number(0)));
        written.body.push(member());
        written.body.push(mir::Statement::Loop {
            condition: mir::Expression::Binary(
                mir::Binary::GreaterOrEqual,
                Type::Int,
                Box::new(local(field)),
                Box::new(number(0)),
            ),
            body: chosen,
            step: vec![mir::Statement::Set(first, mir::Expression::Bool(false)), member()],
            test_first: true,
        });
        written.body.push(when(equal(Type::Int, local(field), number(FAILED)), vec![none()]));
        written.body.append(&mut after);
        let made = mir::Expression::New(info.id, signature.id, arguments);
        let made = if given.is_empty() { made } else { mir::Expression::Initialize(Box::new(made), info.id, given) };
        if kept.is_empty() {
            written.body.push(give(made));

            return Some(());
        }
        let object = written.local(Type::Object);
        written.body.push(mir::Statement::Set(object, made));
        for (field, has, held) in kept {
            let set = mir::Expression::SetField(Box::new(local(object)), info.id, field, Box::new(local(held)));
            written.body.push(when(local(has), vec![mir::Statement::Evaluate(set)]));
        }
        written.body.push(give(local(object)));

        Some(())
    }
}

/// What a function that read nothing gives, which no code reads.
fn nothing(kind: Type) -> mir::Expression {
    match kind {
        Type::Int => number(0),
        Type::Float => mir::Expression::Float(0.0),
        Type::Bool => mir::Expression::Bool(false),
        kind => mir::Expression::Null(kind),
    }
}
