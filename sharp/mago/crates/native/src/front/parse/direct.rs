//! `Json.parse<T>(text)`, spec section 22, where the value is built while the text is read.
//!
//! Each type has one function that takes the text being read, as `sharp_json_start` gives it, and gives the value that
//! is next in it. An object is built as soon as its fields are read. The value is only good when each part of the text
//! fits its type, which `sharp_json_finish` answers. Else the library's `Json.parse` reads the text again, which lists
//! each bad part. So the types read here are those whose objects can be built twice with no one telling: none of their
//! constructors runs a statement of the program.

use mago_syntax::cst::Expression;

use super::CONSTRUCTOR;
use super::Concrete;
use super::Declared;
use super::Front;
use super::Instance;
use super::Kind;
use super::Source;
use super::Tables;
use super::Type;
use super::Written;
use super::any_shape;
use super::case_classes;
use super::case_of;
use super::equal;
use super::give;
use super::local;
use super::mir;
use super::nothing;
use super::number;
use super::scalars;
use super::text;
use super::union_of;
use super::variants;
use super::when;
use crate::front::Body;

/// The text a function reads from.
const PULL: mir::Local = mir::Local(0);

/// What ends an object's keys.
const END: i64 = -1;

const UNREAD: &str = "A `Json.parse` of this type";

/// A question to the text being read.
fn ask(symbol: &'static str, kind: Type) -> mir::Expression {
    mir::Expression::Runtime(symbol, kind, vec![local(PULL)])
}

fn misfit() -> mir::Statement {
    mir::Statement::Evaluate(ask("sharp_json_misfit", Type::Bool))
}

fn unless(condition: mir::Expression, otherwise: Vec<mir::Statement>) -> mir::Statement {
    mir::Statement::If { condition, then: Vec::new(), otherwise }
}

/// Runs `body` while `condition` holds.
fn each(condition: mir::Expression, body: Vec<mir::Statement>, step: Vec<mir::Statement>) -> mir::Statement {
    mir::Statement::Loop { condition, body, step, test_first: true }
}

/// Whether the constructor only keeps what it is given, and each field is one it is given.
fn only_keeps(template: &Declared) -> bool {
    template.empty_constructor
        && !template.conditional_constructor
        && !template.impure_construction
        && !template.is_abstract
        && template.base.is_none()
        && template.exception.is_none()
        && template.variant.is_none()
        && template.initialized.iter().all(|field| {
            let parameters = template.reflected.iter().flat_map(|reflected| &reflected.parameters);

            parameters.into_iter().any(|parameter| parameter.name == *field)
        })
}

/// Whether the type is one of the library's that reads its own value, as `Instant` does.
fn reads_itself(template: &Declared, class: &[u8]) -> bool {
    let declares = template.methods.iter().any(|method| method.name == b"parse" && method.is_static);

    class.starts_with(b"sharp\\")
        && !class.starts_with(b"sharp\\security\\")
        && template.kind != Kind::Enum
        && (declares || template.kind == Kind::Struct && template.backed)
}

/// Whether a key is one the text may hold as it is written here, and short enough for its length to be one byte.
fn is_plain(key: &[u8]) -> bool {
    key.len() < 250 && key.iter().all(|byte| matches!(byte, b' '..=b'~') && !matches!(byte, b'"' | b'\\'))
}

impl Front<'_, '_> {
    /// The function that gives the `Result` of the call `parse` for a JSON text, or null where the text doesn't fit, or
    /// none where the type is only read from an array of the whole text.
    pub(in crate::front) fn direct_parse(&self, body: &Body<'_>, parse: &Expression<'_>) -> Option<mir::FunctionId> {
        let tables = body.tables;
        let read = self.class_of(body, parse)?.arguments.into_iter().next()?;
        let whole = matches!(read, Concrete::Value(Type::Mixed));
        if whole || self.classes_below(tables, &read).is_some() || !self.reads_directly(tables, &read, &mut Vec::new())
        {
            return None;
        }
        let (ok, _) = self.data_case(body, parse, b"sharp\\result", b"Ok")?;
        let made = self.method_of(tables, &case_of(b"ok", &ok.arguments), CONSTRUCTOR, Vec::new())?;
        let name = format!("direct parse {read:?}");
        if let Some(function) = tables.reflection(&name) {
            return Some(function);
        }

        let mut written = Written { locals: vec![Type::Text], body: Vec::new() };
        let json = local(mir::Local(0));
        let pull = written.local(Type::Int);
        let out = written.local(read.kind());
        let started = mir::Expression::Runtime("sharp_json_start", Type::Int, vec![json]);
        written.body.push(mir::Statement::Set(pull, started));
        let reader = self.direct_reader(tables, &read).ok()?;
        written.body.push(mir::Statement::Set(out, mir::Expression::Call(reader, vec![local(pull)])));
        let sound = mir::Expression::Runtime("sharp_json_finish", Type::Bool, vec![local(pull)]);
        written.body.push(when(sound, vec![give(mir::Expression::New(ok.id, made.id, vec![local(out)]))]));
        written.body.push(give(mir::Expression::Null(Type::Object)));
        let function = tables.number_function();
        tables.keep_reflection(name, function);
        tables.write_reflection("direct parse", function, 1, written.locals, Type::Object, written.body);

        Some(function)
    }

    /// Whether each part of the type is one that [`Front::direct_reader`] reads. `open` are the classes being asked of.
    fn reads_directly(&self, tables: &Tables, kind: &Concrete, open: &mut Vec<Instance>) -> bool {
        if scalars(kind) {
            return true;
        }
        match kind {
            Concrete::Nullable(held) => self.reads_directly(tables, held, open),
            Concrete::List(element) => self.reads_directly(tables, element, open),
            Concrete::Map(key, value) => {
                let boxed = matches!(&**value, Concrete::Nullable(held) if !matches!(**held, Concrete::Object(_)));

                key.kind() == Type::Text && !boxed && self.reads_directly(tables, value, open)
            }
            Concrete::Object(instance) => {
                if open.contains(instance) {
                    return true;
                }
                open.push(instance.clone());

                self.object_reads_directly(tables, instance, open)
            }
            _ => false,
        }
    }

    fn object_reads_directly(&self, tables: &Tables, instance: &Instance, open: &mut Vec<Instance>) -> bool {
        let Some(template) = tables.templates.get(&instance.class) else {
            return false;
        };
        if !variants(tables, &instance.class).is_empty() {
            return false;
        }
        if reads_itself(template, &instance.class) {
            return true;
        }
        if template.kind == Kind::Enum {
            return template.backed
                && !template.cases.is_empty()
                && template.cases.iter().all(|(_, value)| value.is_some());
        }
        let declares = template.methods.iter().any(|method| method.name == b"parse" && method.is_static);
        let states = case_classes(&tables.templates, instance);
        if declares || template.backed || !states.is_empty() || !only_keeps(template) {
            return false;
        }
        let Some(fields) = self.direct_fields(tables, instance, template) else {
            return false;
        };

        fields.iter().all(|field| is_plain(&field.key) && self.reads_directly(tables, &field.kind, open))
    }

    /// The fields of the object, in the order its JSON has them, or none where the constructor takes something else.
    fn direct_fields(&self, tables: &Tables, instance: &Instance, template: &Declared) -> Option<Vec<DirectField>> {
        let Some(mir::Json::Object { tag: None, fields }) = &template.json else {
            return None;
        };
        let arguments = &self.info(tables, instance)?.arguments;
        let constructor = template.methods.iter().find(|method| method.name == CONSTRUCTOR)?;
        let reflected = template.reflected.as_ref()?;
        let parameters = &reflected.parameters;
        if fields.len() != parameters.len() || constructor.parameters.len() != parameters.len() {
            return None;
        }
        let mut read = Vec::with_capacity(fields.len());
        for mir::Member { key, held: name, omits_null, .. } in fields {
            let position = parameters.iter().position(|parameter| parameter.name == *name)?;
            if union_of(tables, template, name).is_some() {
                return None;
            }
            let kind = constructor.parameters.get(position)?.with(arguments)?;
            let default = match &parameters.get(position)?.default {
                Some(default) => Some(default.value(kind.kind(), &tables.classes)?),
                None if *omits_null || matches!(kind, Concrete::Nullable(_) | Concrete::Value(Type::Mixed)) => {
                    Some(mir::Expression::Null(kind.kind()))
                }
                None => None,
            };
            read.push(DirectField { key: key.clone(), position, kind, default });
        }

        Some(read)
    }

    /// Writes the next value of the text to `held`.
    fn direct_statements(
        &self,
        tables: &Tables,
        kind: &Concrete,
        held: mir::Local,
    ) -> Result<Vec<mir::Statement>, &'static str> {
        if let Concrete::Nullable(inner) = kind {
            let maybe = kind.kind();
            let value = self.direct_value(tables, inner)?;
            let value = if maybe.is_maybe() { mir::Expression::Some(Box::new(value)) } else { value };

            return Ok(vec![mir::Statement::If {
                condition: ask("sharp_json_take_null", Type::Bool),
                then: vec![mir::Statement::Set(held, mir::Expression::Null(maybe))],
                otherwise: vec![mir::Statement::Set(held, value)],
            }]);
        }

        Ok(vec![mir::Statement::Set(held, self.direct_value(tables, kind)?)])
    }

    /// The next value of the text, of a type that holds no null.
    fn direct_value(&self, tables: &Tables, kind: &Concrete) -> Result<mir::Expression, &'static str> {
        Ok(match kind {
            Concrete::Value(Type::Int) => ask("sharp_json_take_int", Type::Int),
            Concrete::Value(Type::Float) => ask("sharp_json_take_float", Type::Float),
            Concrete::Value(Type::Bool) => ask("sharp_json_take_bool", Type::Bool),
            Concrete::Value(Type::Text) => ask("sharp_json_take_text", Type::Text),
            Concrete::Value(Type::Mixed) => ask("sharp_json_take_any", Type::Mixed),
            kind if scalars(kind) => {
                let shape = text(any_shape(kind).ok_or(UNREAD)?);

                mir::Expression::Runtime("sharp_json_take_shape", kind.kind(), vec![local(PULL), shape])
            }
            kind => mir::Expression::Call(self.direct_reader(tables, kind)?, vec![local(PULL)]),
        })
    }

    /// The function that gives the next value of the text as one of the type, which [`Front::reads_directly`] allows.
    fn direct_reader(&self, tables: &Tables, kind: &Concrete) -> Result<mir::FunctionId, &'static str> {
        let name = format!("direct {kind:?}");
        if let Some(function) = tables.reflection(&name) {
            return Ok(function);
        }
        // The number is kept before the body is written, so a class that holds its own kind reads itself.
        let function = tables.number_function();
        tables.keep_reflection(name, function);
        let mut written = Written { locals: vec![Type::Int], body: Vec::new() };
        match kind {
            Concrete::List(element) => self.direct_list(tables, element, &mut written)?,
            Concrete::Map(_, value) => self.direct_map(tables, kind.kind(), value, &mut written)?,
            Concrete::Object(instance) => {
                let template = tables.templates.get(&instance.class).ok_or(UNREAD)?;
                if reads_itself(template, &instance.class) {
                    self.direct_library_value(tables, kind, &mut written)?;
                } else if template.kind == Kind::Enum {
                    self.direct_case(tables, instance, template, &mut written)?;
                } else {
                    self.direct_object(tables, instance, template, &mut written)?;
                }
            }
            kind => {
                let held = written.local(kind.kind());
                let statements = self.direct_statements(tables, kind, held)?;
                written.body.extend(statements);
                written.body.push(give(local(held)));
            }
        }
        tables.write_reflection("direct", function, 1, written.locals, kind.kind(), written.body);

        Ok(function)
    }

    fn direct_list(&self, tables: &Tables, element: &Concrete, written: &mut Written) -> Result<(), &'static str> {
        let held = element.kind();
        // A list of a `T?` holds each element as a value of any type.
        let slot = element.slot();
        let item = written.local(held);
        let out = written.local(Type::List(slot.element()));
        written.body.push(mir::Statement::Set(out, mir::Expression::List(slot.element(), Vec::new())));
        written.body.push(mir::Statement::Evaluate(ask("sharp_json_enter_list", Type::Bool)));
        let mut turn = self.direct_statements(tables, element, item)?;
        let value = if slot == held { local(item) } else { mir::Expression::Boxed(held, Box::new(local(item))) };
        let append = mir::Statement::Append(mir::Place::Local(out), value);
        turn.push(when(ask("sharp_json_fits", Type::Bool), vec![append]));
        written.body.push(each(ask("sharp_json_has_value", Type::Bool), turn, Vec::new()));
        written.body.push(give(local(out)));

        Ok(())
    }

    fn direct_map(
        &self,
        tables: &Tables,
        kind: Type,
        value: &Concrete,
        written: &mut Written,
    ) -> Result<(), &'static str> {
        let held = value.kind();
        let key = written.local(Type::Text);
        let item = written.local(held);
        let out = written.local(kind);
        let empty = mir::Expression::Table { key: Type::Text, values: held.element(), entries: Vec::new() };
        written.body.push(mir::Statement::Set(out, empty));
        written.body.push(mir::Statement::Evaluate(ask("sharp_json_enter_object", Type::Bool)));
        let mut turn = vec![mir::Statement::Set(key, ask("sharp_json_take_key", Type::Text))];
        turn.extend(self.direct_statements(tables, value, item)?);
        let place = Box::new(mir::Place::Local(out));
        let put = mir::Expression::Put(place, Box::new(local(key)), Some(Box::new(local(item))), Type::Text);
        turn.push(when(ask("sharp_json_fits", Type::Bool), vec![mir::Statement::Evaluate(put)]));
        written.body.push(each(ask("sharp_json_has_key", Type::Bool), turn, Vec::new()));
        written.body.push(give(local(out)));

        Ok(())
    }

    /// Reads a value of the library's as the reader of an array's value does.
    fn direct_library_value(
        &self,
        tables: &Tables,
        kind: &Concrete,
        written: &mut Written,
    ) -> Result<(), &'static str> {
        let errors = self.errors(tables).ok_or(UNREAD)?;
        let reader = self.reader(tables, kind, false, Source { sealed: b"", text: false })?;
        let given = written.local(Type::Mixed);
        let problems = written.local(Type::Object);
        let out = written.local(Type::Object);
        written.body.push(mir::Statement::Set(given, ask("sharp_json_take_any", Type::Mixed)));
        written.body.push(unless(ask("sharp_json_fits", Type::Bool), vec![give(mir::Expression::Null(Type::Object))]));
        written.body.push(mir::Statement::Set(problems, errors.new_one()));
        let arguments = vec![local(given), text(""), local(problems), local(problems)];
        written.body.push(mir::Statement::Set(out, mir::Expression::Call(reader, arguments)));
        let found = mir::Expression::Size(Box::new(errors.fields(problems)));
        written.body.push(unless(equal(Type::Int, found, number(0)), vec![misfit()]));
        written.body.push(give(local(out)));

        Ok(())
    }

    /// Reads the case of a backed enum that has the next value.
    fn direct_case(
        &self,
        tables: &Tables,
        instance: &Instance,
        template: &Declared,
        written: &mut Written,
    ) -> Result<(), &'static str> {
        let info = self.info(tables, instance).ok_or(UNREAD)?;
        let of_text = matches!(template.cases.first(), Some((_, Some(mir::CaseValue::Text(_)))));
        let (kind, symbol) =
            if of_text { (Type::Text, "sharp_json_take_text") } else { (Type::Int, "sharp_json_take_int") };
        let given = written.local(kind);
        written.body.push(mir::Statement::Set(given, ask(symbol, kind)));
        written.body.push(unless(ask("sharp_json_fits", Type::Bool), vec![give(mir::Expression::Null(Type::Object))]));
        for (name, value) in &template.cases {
            let held = match value.as_ref().ok_or(UNREAD)? {
                mir::CaseValue::Int(int) => number(*int),
                mir::CaseValue::Text(held) => text(held),
            };
            let case = *info.cases.get(name).ok_or(UNREAD)?;
            let chosen = give(mir::Expression::Case(info.id, case));
            written.body.push(when(equal(kind, local(given), held), vec![chosen]));
        }
        written.body.push(misfit());
        written.body.push(give(mir::Expression::Null(Type::Object)));

        Ok(())
    }

    /// Reads the fields of an object, in whatever order the text has them, and builds it.
    fn direct_object(
        &self,
        tables: &Tables,
        instance: &Instance,
        template: &Declared,
        written: &mut Written,
    ) -> Result<(), &'static str> {
        let fields = self.direct_fields(tables, instance, template).ok_or(UNREAD)?;
        let class = self.info(tables, instance).ok_or(UNREAD)?;
        let constructor = self.method_of(tables, instance, CONSTRUCTOR, Vec::new()).ok_or(UNREAD)?;
        let key = written.local(Type::Int);
        let mut names = Vec::new();
        let mut places = Vec::with_capacity(fields.len());
        for field in &fields {
            places.push(i64::try_from(names.len()).map_err(|_| UNREAD)?);
            names.push(u8::try_from(field.key.len() + 2).map_err(|_| UNREAD)?);
            names.push(b'"');
            names.extend_from_slice(&field.key);
            names.push(b'"');
        }
        let next = |last| {
            let asked = vec![local(PULL), text(&names), last];

            mir::Statement::Set(key, mir::Expression::Runtime("sharp_json_take_name", Type::Int, asked))
        };

        let mut arguments = vec![None; fields.len()];
        let mut defaults = Vec::new();
        let mut turn = Vec::new();
        for (field, place) in fields.into_iter().zip(places).rev() {
            let held = written.local(field.kind.kind());
            let has = written.local(Type::Bool);
            written.body.push(mir::Statement::Set(has, mir::Expression::Bool(false)));
            written.body.push(mir::Statement::Set(held, nothing(field.kind.kind())));
            let mut then = self.direct_statements(tables, &field.kind, held)?;
            then.push(mir::Statement::Set(has, mir::Expression::Bool(true)));
            turn = vec![mir::Statement::If {
                condition: equal(Type::Int, local(key), number(place)),
                then,
                otherwise: turn,
            }];
            let missing = field.default.map_or_else(misfit, |default| mir::Statement::Set(held, default));
            defaults.push(unless(local(has), vec![missing]));
            *arguments.get_mut(field.position).ok_or(UNREAD)? = Some(local(held));
        }
        written.body.push(mir::Statement::Evaluate(ask("sharp_json_enter_object", Type::Bool)));
        written.body.push(next(number(END)));
        let goes_on =
            mir::Expression::Binary(mir::Binary::Less, Type::Int, Box::new(number(END)), Box::new(local(key)));
        written.body.push(each(goes_on, turn, vec![next(local(key))]));
        written.body.extend(defaults);
        written.body.push(unless(ask("sharp_json_fits", Type::Bool), vec![give(mir::Expression::Null(Type::Object))]));
        let arguments = arguments.into_iter().collect::<Option<Vec<_>>>().ok_or(UNREAD)?;
        written.body.push(give(mir::Expression::New(class.id, constructor.id, arguments)));

        Ok(())
    }
}

/// A field of an object that is read from its JSON.
struct DirectField {
    key: Vec<u8>,
    /// Which argument of the constructor it is.
    position: usize,
    kind: Concrete,
    /// What the field is where the text has no such key, or none where that is a problem.
    default: Option<mir::Expression>,
}
