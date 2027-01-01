//! `parse(value)`, spec section 10: the value of a type that a value of any type holds, or one `ParseError` that lists
//! each bad part under its path, as a `Result`.
//!
//! Each type the program reads has one function, its reader. A reader takes the value, the path it stands at, and two
//! `ParseError`s: one for the problems of the structs and classes it reads, and one for the problems of the value
//! itself, which the caller adds after those.

use std::fmt::Write;

use mago_span::HasSpan;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::Expression;
use mago_word::word;

use super::Binding;
use super::Body;
use super::CONSTRUCTOR;
use super::Concrete;
use super::Declared;
use super::Front;
use super::Instance;
use super::Kind;
use super::Tables;
use super::Union;
use super::Unsupported;
use super::any::any_shape;
use super::case_classes;
use super::is_case_key;
use super::reflect::by_text;
use crate::mir;
use crate::mir::Type;

/// The parameters of a reader.
const INPUT: mir::Local = mir::Local(0);
const PATH: mir::Local = mir::Local(1);
const PROBLEMS: mir::Local = mir::Local(2);
const WALK: mir::Local = mir::Local(3);

/// The library's `ParseError`, as a reader makes and fills one.
#[derive(Clone, Copy)]
struct Errors {
    class: mir::ClassId,
    build: mir::FunctionId,
    fields: usize,
}

impl Errors {
    fn new_one(self) -> mir::Expression {
        let empty = mir::Expression::Table { key: Type::Text, values: mir::Element::Counted, entries: Vec::new() };

        mir::Expression::New(self.class, self.build, vec![empty])
    }

    fn fields(self, holder: mir::Local) -> mir::Expression {
        mir::Expression::Field(Box::new(local(holder)), self.class, self.fields)
    }

    fn place(self, holder: mir::Local) -> mir::Place {
        mir::Place::Field(local(holder), self.class, self.fields)
    }

    fn fields_of(self, error: mir::Expression) -> mir::Expression {
        mir::Expression::Field(Box::new(error), self.class, self.fields)
    }

    /// Adds each problem a `parse` found under a path of its own to the holder, below `path`.
    fn under(self, holder: mir::Local, found: mir::Expression, path: mir::Expression) -> mir::Statement {
        let under = mir::Expression::Mutate("sharp_parse_under", Box::new(self.place(holder)), vec![found, path], None);

        mir::Statement::Evaluate(under)
    }

    /// Adds the problem a `parse` found with its whole value to the holder, at `path`.
    fn here(self, holder: mir::Local, found: mir::Expression, path: mir::Expression) -> mir::Statement {
        let here = mir::Expression::Mutate("sharp_parse_here", Box::new(self.place(holder)), vec![found, path], None);

        mir::Statement::Evaluate(here)
    }

    /// Records `problem` at `path` in the holder.
    fn note(self, holder: mir::Local, path: mir::Expression, problem: mir::Expression) -> mir::Statement {
        let put =
            mir::Expression::Put(Box::new(self.place(holder)), Box::new(path), Some(Box::new(problem)), Type::Text);

        mir::Statement::Evaluate(put)
    }

    /// Adds each problem of a `Map`'s entry to the holder, writing the entry's path, `read`, as `written`.
    fn merge_entry(
        self,
        holder: mir::Local,
        found: mir::Expression,
        read: mir::Expression,
        written: mir::Expression,
    ) -> mir::Statement {
        let arguments = vec![found, read, written];
        let merge = mir::Expression::Mutate("sharp_parse_entry", Box::new(self.place(holder)), arguments, None);

        mir::Statement::Evaluate(merge)
    }

    /// Adds each problem of the `Map` `found` to the holder, under `path`.
    fn merge(self, holder: mir::Local, found: mir::Expression, path: mir::Expression) -> mir::Statement {
        let merge = mir::Expression::Mutate("sharp_parse_merge", Box::new(self.place(holder)), vec![found, path], None);

        mir::Statement::Evaluate(merge)
    }
}

/// Where a reader's value comes from.
#[derive(Clone, Copy)]
struct Source<'field> {
    /// The field a `Secret` that stands in no field of its own is encrypted for, and empty for none.
    sealed: &'field [u8],
    /// Whether it is text, as a query holds, which a number and a bool are read from.
    text: bool,
}

/// What `sharp_parse_text` reads text as.
const AS_INT: i64 = 0;
const AS_FLOAT: i64 = 1;
const AS_BOOL: i64 = 2;

/// How a `Map`'s keys are read from their text.
#[derive(Clone, Copy)]
enum Keys<'read> {
    Text,
    /// An `int` is the key whose text PHP writes the same way, so "01" is none.
    Int,
    /// A case of the key's enum.
    Case(&'read Concrete),
}

impl Keys<'_> {
    fn kind(self) -> Type {
        match self {
            Keys::Text => Type::Text,
            Keys::Int => Type::Int,
            Keys::Case(case) => case.kind(),
        }
    }
}

/// A function being written.
struct Written {
    locals: Vec<Type>,
    body: Vec<mir::Statement>,
}

impl Written {
    fn local(&mut self, kind: Type) -> mir::Local {
        self.locals.push(kind);

        mir::Local(self.locals.len() - 1)
    }

    /// Reads the number or the bool the value holds as text, as `read_as` says, and leaves any other value.
    fn convert_text(&mut self, read_as: i64) {
        let asked = vec![local(INPUT), number(read_as)];
        let read = mir::Expression::Runtime("sharp_parse_text", Type::Mixed, asked);
        self.body.push(mir::Statement::Set(INPUT, read));
    }

    /// Records in the walk's problems that the value is not what `expected` names, and gives `nothing`.
    fn refuse(&mut self, errors: Errors, expected: &str, nothing: mir::Expression) {
        let given = vec![local(INPUT), text(expected)];
        let problem = mir::Expression::Runtime("sharp_parse_problem", Type::Text, given);
        self.body.push(errors.note(WALK, local(PATH), problem));
        self.body.push(mir::Statement::Return(Some(nothing)));
    }
}

fn local(held: mir::Local) -> mir::Expression {
    mir::Expression::Local(held)
}

fn text(written: impl AsRef<[u8]>) -> mir::Expression {
    mir::Expression::Text(written.as_ref().to_vec())
}

fn number(written: i64) -> mir::Expression {
    mir::Expression::Int(written)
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

/// What a reader that read nothing gives, which no code reads.
fn nothing(kind: Type) -> mir::Expression {
    match kind {
        Type::Int => number(0),
        Type::Float => mir::Expression::Float(0.0),
        Type::Bool => mir::Expression::Bool(false),
        kind => mir::Expression::Null(kind),
    }
}

fn not_compiled(written: &str, kind: Type) -> mir::Expression {
    let message = text(format!("`parse` of {written} is not compiled yet."));
    let error = mir::Expression::Exception(mir::Exception::Error, Box::new(message));

    mir::Expression::Throw(Box::new(error), kind)
}

/// The path of the key below the path of the value being read, as "lines.sku", or "sku" for the whole value's.
fn below(key: &[u8]) -> mir::Expression {
    let whole = equal(Type::Text, local(PATH), text(""));
    let joined = mir::Expression::Join(vec![local(PATH), text("."), text(key)]);

    mir::Expression::Conditional(Box::new(whole), Box::new(text(key)), Box::new(joined))
}

/// The names as a problem lists them: "h1, h2 or null".
fn listed(names: &[String]) -> String {
    let mut written = String::new();
    for (at, name) in names.iter().enumerate() {
        let joint = match at {
            0 => "",
            _ if at + 1 == names.len() => " or ",
            _ => ", ",
        };
        let _ = write!(written, "{joint}{name}");
    }

    written
}

/// Whether `sharp_parse` reads the type whole: it holds no object, its `Map`s have `string` keys, and its `Set`s hold
/// `int`s or `string`s.
fn scalars(kind: &Concrete) -> bool {
    match kind {
        Concrete::Value(Type::Int | Type::Float | Type::Bool | Type::Text | Type::Mixed) => true,
        Concrete::Nullable(held) => scalars(held),
        // A list of a `T?` holds each element as a value of any type, which is not read here yet.
        Concrete::List(element) => !matches!(**element, Concrete::Nullable(_)) && scalars(element),
        Concrete::Map(key, value) => matches!(key.kind(), Type::Int | Type::Text) && scalars(value),
        Concrete::Set(element) => matches!(**element, Concrete::Value(Type::Int | Type::Text)),
        _ => false,
    }
}

/// Whether a collection holds a number or a bool at some depth.
fn typed(kind: &Concrete) -> bool {
    match kind {
        Concrete::Value(Type::Int | Type::Float | Type::Bool) => true,
        Concrete::Nullable(held) | Concrete::List(held) | Concrete::Map(_, held) | Concrete::Set(held) => typed(held),
        _ => false,
    }
}

impl Front<'_, '_> {
    /// Whether `class` is `List`, `Map` or `Set`.
    pub(super) fn names_collection(&self, class: &Expression<'_>) -> bool {
        let name = match class {
            Expression::Identifier(name) => name,
            Expression::ConstantAccess(access) => &access.name,
            _ => return false,
        };
        let name = self.checked.names().get(name).to_ascii_lowercase();

        matches!(name.as_slice(), b"sharp\\list" | b"sharp\\map" | b"sharp\\set")
    }

    /// Whether `class` names a struct or a class that declares no `parse`, so it has the one the language gives it.
    pub(super) fn parses_itself(&self, tables: &Tables, class: &Expression<'_>) -> bool {
        let name = match class {
            Expression::Identifier(name) => name,
            Expression::ConstantAccess(access)
                if matches!(self.checked.names().binding(&access.name), Some(Binding::Class)) =>
            {
                &access.name
            }
            _ => return false,
        };
        let template = tables.templates.get(&self.checked.names().get(name).to_ascii_lowercase());

        template.is_some_and(|template| template.methods.iter().all(|method| method.name != b"parse"))
    }

    /// `List<T>.parse(value)`, whose `Result` the call gives.
    pub(super) fn parsed(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        arguments: &ArgumentList<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let mut given = arguments.arguments.iter();
        let (Some(value), None) = (given.next(), given.next()) else {
            return self.refuse(expression, "A `parse` without its one value");
        };
        let value = match value {
            Argument::Positional(value) => value.value,
            Argument::Named(value) => value.value,
        };
        let value = self.expression_as(body, value, Some(Type::Mixed))?;

        self.parse_of(body, expression, None, value, false)
    }

    /// `Internal.parseAs(type, value, text)`, which the library's `parse` methods call.
    pub(super) fn parsed_as(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        arguments: &ArgumentList<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let mut given = arguments.arguments.iter();
        let (Some(Argument::Positional(class)), Some(Argument::Positional(value)), Some(Argument::Positional(read))) =
            (given.next(), given.next(), given.next())
        else {
            return self.refuse(expression, "A `parse` with named arguments");
        };
        let mir::Expression::Bool(from_text) = self.expression(body, read.value)? else {
            return self.refuse(expression, "A `parse` that reads its value as text or not while it runs");
        };
        let class = self.expression(body, class.value)?;
        let value = self.expression_as(body, value.value, Some(Type::Mixed))?;

        self.parse_of(body, expression, Some(class), value, from_text)
    }

    /// The `Result` the call gives for `value`: its type's, or the type's of the class value `class` when the class
    /// value can name one below it.
    fn parse_of(
        &self,
        body: &Body<'_>,
        expression: &Expression<'_>,
        class: Option<mir::Expression>,
        value: mir::Expression,
        from_text: bool,
    ) -> Result<mir::Expression, Unsupported> {
        let tables = body.tables;
        let from = Source { sealed: b"", text: from_text };
        let read = self.class_of(body, expression).and_then(|result| result.arguments.into_iter().next());
        let Some(read) = read else {
            return self.refuse(expression, "A `parse` whose `Result` has no known type");
        };
        let ok = self.data_case(body, expression, b"sharp\\result", b"Ok");
        let err = self.data_case(body, expression, b"sharp\\result", b"Err");
        let (Some((ok, _)), Some((err, _)), Some(errors)) = (ok, err, self.errors(tables)) else {
            return self.refuse(expression, "A `parse` without the library's `Result`");
        };
        let made = |instance: Instance| self.method_of(tables, &instance, CONSTRUCTOR, Vec::new());
        let (Some(ok_made), Some(err_made)) =
            (made(case_of(b"ok", &ok.arguments)), made(case_of(b"err", &err.arguments)))
        else {
            return self.refuse(expression, "A `parse` without the library's `Result`");
        };
        let below = class.is_some().then(|| self.classes_below(tables, &read)).flatten();
        let name = format!("parse {read:?} {} {from_text}", below.is_some());
        let call = |function, class: Option<mir::Expression>, value| {
            let arguments = match class {
                Some(class) if below.is_some() => vec![class, value],
                Some(class) => return then(class, mir::Expression::Call(function, vec![value])),
                None => vec![value],
            };

            mir::Expression::Call(function, arguments)
        };
        if let Some(function) = tables.reflection(&name) {
            return Ok(call(function, class, value));
        }

        let parameters = if below.is_some() { vec![Type::Text, Type::Mixed] } else { vec![Type::Mixed] };
        let taken = parameters.len();
        let mut written = Written { locals: parameters, body: Vec::new() };
        let input = mir::Local(taken - 1);
        let problems = written.local(Type::Object);
        let walk = written.local(Type::Object);
        written.body.push(mir::Statement::Set(problems, errors.new_one()));
        written.body.push(mir::Statement::Set(walk, errors.new_one()));
        let reading =
            |function| mir::Expression::Call(function, vec![local(input), text(""), local(problems), local(walk)]);
        let held = match &below {
            None => {
                let reader = self
                    .reader(tables, &read, false, from)
                    .map_err(|construct| self.unsupported(expression.span().start.offset, construct))?;

                reading(reader)
            }
            Some(classes) => {
                let mut arms = Vec::new();
                for (class_text, instance) in classes {
                    let reader = self.reader(tables, &Concrete::Object(instance.clone()), false, from);
                    let named = String::from_utf8_lossy(class_text);
                    let arm = reader.map_or_else(|_| not_compiled(&named, Type::Object), &reading);
                    arms.push((class_text.clone(), arm));
                }

                by_text(arms, mir::Local(0), &not_compiled("this class", Type::Object))
            }
        };
        let out = written.local(read.kind());
        written.body.push(mir::Statement::Set(out, held));
        written.body.push(errors.merge(problems, errors.fields(walk), text("")));
        let sound = equal(Type::Int, mir::Expression::Size(Box::new(errors.fields(problems))), number(0));
        written.body.push(when(sound, vec![give(mir::Expression::New(ok.id, ok_made.id, vec![local(out)]))]));
        written.body.push(give(mir::Expression::New(err.id, err_made.id, vec![local(problems)])));
        let function = tables.number_function();
        tables.keep_reflection(name, function);
        tables.write_reflection("parse", function, taken, written.locals, Type::Object, written.body);

        Ok(call(function, class, value))
    }

    /// Each class a class value of the type can name, by its text, when it can name more than the type itself.
    fn classes_below(&self, tables: &Tables, read: &Concrete) -> Option<Vec<(Vec<u8>, Instance)>> {
        let bound = match read {
            Concrete::Value(Type::Object) => None,
            Concrete::Object(instance) if instance.arguments.is_empty() => Some(instance.class.clone()),
            _ => return None,
        };
        // The codebase keys a PHP# class by its name as written.
        let keyed = |template: &Declared| {
            let written = template.name.iter().map(|byte| if *byte == b'.' { b'\\' } else { *byte });

            self.codebase.class_key(word(written.collect::<Vec<_>>().as_slice()))
        };
        let parent = bound.as_ref().and_then(|class| tables.templates.get(class)).map(keyed);
        let mut found = Vec::new();
        for (key, template) in &tables.templates {
            // A family's variant is read by its tag, so a bound that is a class leaves it to its family.
            let by_tag = bound.is_some() && template.variant.is_some();
            if !template.type_parameters.is_empty() || template.is_abstract || by_tag {
                continue;
            }
            // A `parse` that takes more than the value, as `Int.parse` does, reads a number and builds no object.
            let takes_more = |method: &super::DeclaredMethod| method.name == b"parse" && method.parameters.len() > 1;
            if template.methods.iter().any(takes_more) {
                continue;
            }
            if parent.is_some_and(|parent| !self.codebase.is_instance_of(keyed(template), parent)) {
                continue;
            }
            let instance = Instance { class: key.clone(), arguments: Vec::new() };
            let class = Concrete::Object(instance.clone());
            if let Some(text) = super::type_of::type_text(&tables.templates, &tables.interfaces, &class) {
                found.push((text, instance));
            }
        }
        let only_itself = found.len() == 1 && found.iter().all(|(_, instance)| bound.as_ref() == Some(&instance.class));
        let is_family = bound.as_ref().is_some_and(|class| !variants(tables, class).is_empty());

        (!only_itself && !is_family).then_some(found)
    }

    fn errors(&self, tables: &Tables) -> Option<Errors> {
        let instance = Instance { class: b"sharp\\parseerror".to_vec(), arguments: Vec::new() };
        let info = self.info(tables, &instance)?;
        let build = self.method_of(tables, &instance, CONSTRUCTOR, Vec::new())?;
        let fields = info.fields.get(b"fields".as_slice())?.0;

        Some(Errors { class: info.id, build: build.id, fields })
    }

    /// The reader of the type, or of its `T?` when `nullable`, or what it holds that is not compiled. A `Secret` it
    /// reads outside a class's field is encrypted for the field `sealed` names.
    fn reader(
        &self,
        tables: &Tables,
        read: &Concrete,
        nullable: bool,
        from: Source<'_>,
    ) -> Result<mir::FunctionId, &'static str> {
        if let Concrete::Nullable(held) = read {
            return self.reader(tables, held, true, from);
        }
        let mut name = format!("read {read:?} {nullable} {} ", from.text);
        name.extend(from.sealed.iter().map(|&byte| char::from(byte)));
        if let Some(function) = tables.reflection(&name) {
            return Ok(function);
        }
        // The number is kept before the body is written, so a class that holds its own kind reads itself.
        let function = tables.number_function();
        tables.keep_reflection(name, function);
        let kind = if nullable { read.kind().maybe() } else { read.kind() };
        let parameters = vec![Type::Mixed, Type::Text, Type::Object, Type::Object];
        let mut written = Written { locals: parameters, body: Vec::new() };
        let done = self.read_into(tables, read, nullable, from, &mut written);
        if done.is_err() {
            written.body = vec![give(not_compiled("this type", kind))];
        }
        tables.write_reflection("read", function, 4, written.locals, kind, written.body);

        done.map(|()| function)
    }

    fn read_into(
        &self,
        tables: &Tables,
        read: &Concrete,
        nullable: bool,
        from: Source<'_>,
        written: &mut Written,
    ) -> Result<(), &'static str> {
        const UNREAD: &str = "A `parse` of this type";

        let errors = self.errors(tables).ok_or("A `parse` without the library's `ParseError`")?;
        let kind = if nullable { read.kind().maybe() } else { read.kind() };
        let some = |value| match kind {
            Type::MaybeInt | Type::MaybeFloat | Type::MaybeBool => mir::Expression::Some(Box::new(value)),
            _ => value,
        };
        if nullable {
            let null = mir::Expression::IsNull(Box::new(local(INPUT)));
            written.body.push(when(null, vec![give(mir::Expression::Null(kind))]));
        }
        let mut expected = spelled(tables, read).ok_or(UNREAD)?;
        if nullable {
            expected.push('?');
        }
        let is = |kind| mir::Expression::IsKind(kind, Box::new(local(INPUT)));
        let unboxed = |kind| mir::Expression::Unboxed(kind, Box::new(local(INPUT)));
        if from.text {
            let read_as = match read {
                Concrete::Value(Type::Int) => Some(AS_INT),
                Concrete::Value(Type::Float) => Some(AS_FLOAT),
                Concrete::Value(Type::Bool) => Some(AS_BOOL),
                _ => None,
            };
            if let Some(read_as) = read_as {
                written.convert_text(read_as);
            }
        }
        match read {
            Concrete::Value(Type::Mixed) => written.body.push(give(local(INPUT))),
            Concrete::Value(scalar @ (Type::Int | Type::Float | Type::Bool | Type::Text)) => {
                written.body.push(when(is(*scalar), vec![give(some(unboxed(*scalar)))]));
                if *scalar == Type::Float {
                    let widened = mir::Expression::IntToFloat(Box::new(unboxed(Type::Int)));
                    written.body.push(when(is(Type::Int), vec![give(some(widened))]));
                }
                written.refuse(errors, &expected, nothing(kind));
            }
            // A number or a bool in a collection read from text is converted by its own reader.
            Concrete::List(_) | Concrete::Map(..) | Concrete::Set(_)
                if scalars(read) && !(from.text && typed(read)) =>
            {
                let whole = if nullable { Concrete::Nullable(Box::new(read.clone())) } else { read.clone() };
                let shape = any_shape(&whole).ok_or(UNREAD)?;
                let out = written.local(kind);
                let found = written.local(Type::Table { text: true, values: mir::Element::Counted });
                let fits = mir::Expression::Parsed(shape, Box::new(local(INPUT)), out, found);
                written.body.push(when(fits, vec![give(local(out))]));
                written.body.push(errors.merge(WALK, local(found), local(PATH)));
                written.body.push(give(nothing(kind)));
            }
            Concrete::List(element) => self.read_elements(tables, errors, element, None, from, &expected, written)?,
            // The elements are read into a `List`, from their text or as objects, whose values the `Set` then takes.
            Concrete::Set(element) if from.text && typed(read) || !matches!(**element, Concrete::Value(_)) => {
                let list = self.reader(tables, &Concrete::List(element.clone()), false, from)?;
                let listed = written.local(Type::List(element.kind().element()));
                let out = written.local(kind);
                let found = written.local(Type::Table { text: true, values: mir::Element::Counted });
                let count = || mir::Expression::Size(Box::new(errors.fields(WALK)));
                let before = written.local(Type::Int);
                // An array that is no list is read by its values.
                let values = mir::Expression::Runtime("sharp_parse_values", Type::Mixed, vec![local(INPUT)]);
                written.body.push(mir::Statement::Set(INPUT, values));
                let asked = mir::Expression::Runtime("sharp_parse_kind", Type::Int, vec![local(INPUT)]);
                let mut refused = Written { locals: Vec::new(), body: Vec::new() };
                refused.refuse(errors, &expected, nothing(kind));
                let listable = equal(Type::Int, asked, number(3));
                written.body.push(mir::Statement::If {
                    condition: listable,
                    then: Vec::new(),
                    otherwise: refused.body,
                });
                written.body.push(mir::Statement::Set(before, count()));
                let read = mir::Expression::Call(list, vec![local(INPUT), local(PATH), local(PROBLEMS), local(WALK)]);
                written.body.push(mir::Statement::Set(listed, read));
                let failed =
                    mir::Expression::Binary(mir::Binary::Less, Type::Int, Box::new(local(before)), Box::new(count()));
                written.body.push(when(failed, vec![give(nothing(kind))]));
                if !matches!(**element, Concrete::Value(_)) {
                    self.filled(tables, element, listed, out, written)?;

                    return Ok(());
                }
                let shape = any_shape(&Concrete::Set(element.clone())).ok_or(UNREAD)?;
                let array = any_shape(&Concrete::List(element.clone())).ok_or(UNREAD)?;
                let boxed = mir::Expression::Collected(array, Box::new(local(listed)));
                let fits = mir::Expression::Parsed(shape, Box::new(boxed), out, found);
                written.body.push(when(fits, vec![give(local(out))]));
                written.body.push(errors.merge(WALK, local(found), local(PATH)));
                written.body.push(give(nothing(kind)));
            }
            Concrete::Map(key, value) => {
                let keys = match &**key {
                    key if key.kind() == Type::Text => Keys::Text,
                    Concrete::Value(Type::Int) => Keys::Int,
                    key if is_case_key(tables, key) => Keys::Case(key),
                    _ => return Err(UNREAD),
                };
                let table = Some((read.kind(), keys));
                self.read_elements(tables, errors, value, table, from, &expected, written)?;
            }
            Concrete::Tuple(elements) => self.read_tuple(tables, errors, elements, from, &expected, written)?,
            Concrete::Object(instance) => {
                self.read_object(tables, errors, instance, nullable, from, &expected, written)?;
            }
            _ => return Err(UNREAD),
        }

        Ok(())
    }

    /// Reads each element of a `List`, or each value of the `Map` of the type `table`.
    fn read_elements(
        &self,
        tables: &Tables,
        errors: Errors,
        element: &Concrete,
        table: Option<(Type, Keys<'_>)>,
        from: Source<'_>,
        expected: &str,
        written: &mut Written,
    ) -> Result<(), &'static str> {
        let reader = self.reader(tables, element, false, from)?;
        let held = element.kind();
        let shaped = written.local(Type::Int);
        let asked = mir::Expression::Runtime("sharp_parse_kind", Type::Int, vec![local(INPUT)]);
        written.body.push(mir::Statement::Set(shaped, asked));
        let wrong = match table {
            // An array, a list or not.
            Some(_) => mir::Expression::Or(
                Box::new(equal(Type::Int, local(shaped), number(0))),
                Box::new(equal(Type::Int, local(shaped), number(2))),
            ),
            None => mir::Expression::Binary(mir::Binary::Less, Type::Int, Box::new(local(shaped)), Box::new(number(3))),
        };
        let kind = table.map_or(Type::List(held.element()), |(kind, _)| kind);
        let mut refused = Written { locals: Vec::new(), body: Vec::new() };
        refused.refuse(errors, expected, nothing(kind));
        written.body.push(when(wrong, refused.body));

        let (symbol, key) = match table {
            Some(_) => ("sharp_parse_keys", Type::Text),
            None => ("sharp_parse_entries", Type::Mixed),
        };
        let entries = written.local(Type::List(key.element()));
        let index = written.local(Type::Int);
        let each = written.local(key);
        let path = written.local(Type::Text);
        let before = written.local(Type::Int);
        let item = written.local(held);
        let out = written.local(kind);
        let asked = mir::Expression::Runtime(symbol, Type::List(key.element()), vec![local(INPUT)]);
        written.body.push(mir::Statement::Set(entries, asked));
        written.body.push(mir::Statement::Set(index, number(0)));
        let empty = match table {
            Some((_, keys)) => mir::Expression::Table { key: keys.kind(), values: held.element(), entries: Vec::new() },
            None => mir::Expression::List(held.element(), Vec::new()),
        };
        written.body.push(mir::Statement::Set(out, empty));

        let count = || {
            let size = |holder| Box::new(mir::Expression::Size(Box::new(errors.fields(holder))));

            mir::Expression::Binary(mir::Binary::Add, Type::Int, size(PROBLEMS), size(WALK))
        };
        let at = mir::Expression::Index(Box::new(local(entries)), Box::new(local(index)), key);
        let (value, named) = match table {
            Some(_) => {
                let given = vec![local(INPUT), local(each)];
                let value = mir::Expression::Runtime("sharp_parse_get", Type::Mixed, given);

                (value, mir::Expression::Join(vec![local(PATH), text("[\""), local(each), text("\"]")]))
            }
            None => {
                let place = mir::Expression::IntToText(Box::new(local(index)));

                (local(each), mir::Expression::Join(vec![local(PATH), text("["), place, text("]")]))
            }
        };
        // An entry of an `int` key has a holder of its own, whose paths are rewritten once its key is known.
        let walk = match table {
            Some((_, Keys::Int)) => written.local(Type::Object),
            _ => WALK,
        };
        let read = mir::Expression::Call(reader, vec![value, local(path), local(PROBLEMS), local(walk)]);
        // A collection of a `T?` that is no pointer holds each as a value of any type.
        let kept_value = match held {
            Type::MaybeInt | Type::MaybeFloat | Type::MaybeBool => mir::Expression::Boxed(held, Box::new(local(item))),
            _ => local(item),
        };
        let mut turn =
            vec![mir::Statement::Set(each, at), mir::Statement::Set(path, named), mir::Statement::Set(before, count())];
        let text_of_key = || mir::Expression::Boxed(Type::Text, Box::new(local(each)));
        // The key's local, and what reads it before the value and after it. An `int`'s problem is noted before, so the
        // value's own problem at the same path replaces it, as in PHP's engine.
        let (key, early, late) = match table {
            Some((_, Keys::Int)) => {
                let read = written.local(Type::Mixed);
                let found = written.local(Type::Int);
                let asked = vec![text_of_key(), number(AS_INT)];
                let converted = mir::Expression::Runtime("sharp_parse_text", Type::Mixed, asked);
                let is = mir::Expression::IsKind(Type::Int, Box::new(local(read)));
                let unboxed = || mir::Expression::Unboxed(Type::Int, Box::new(local(read)));
                let spelled = mir::Expression::IntToText(Box::new(unboxed()));
                let same = equal(Type::Text, spelled, local(each));
                let problem = vec![text_of_key(), text("int")];
                let problem = mir::Expression::Runtime("sharp_parse_problem", Type::Text, problem);
                let problem = mir::Expression::Join(vec![text("key "), problem]);
                // The entry is read under its key's text, and the problems of its value write an `int` key bare.
                let bare = written.local(Type::Text);
                let place = mir::Expression::Join(vec![local(PATH), text("["), local(each), text("]")]);
                let checked = mir::Statement::If {
                    condition: mir::Expression::And(Box::new(is), Box::new(same)),
                    then: vec![mir::Statement::Set(found, unboxed()), mir::Statement::Set(bare, place)],
                    otherwise: vec![errors.note(walk, local(path), problem)],
                };
                let early = vec![
                    mir::Statement::Set(walk, errors.new_one()),
                    mir::Statement::Set(bare, local(path)),
                    mir::Statement::Set(read, converted),
                    checked,
                ];
                let late = errors.merge_entry(WALK, errors.fields(walk), local(path), local(bare));

                (found, early, Some(late))
            }
            Some((_, Keys::Case(case))) => {
                let reader = self.reader(tables, case, false, Source { sealed: b"", text: true })?;
                let found = written.local(case.kind());
                let arguments = vec![text_of_key(), local(path), local(PROBLEMS), local(WALK)];

                (found, Vec::new(), Some(mir::Statement::Set(found, mir::Expression::Call(reader, arguments))))
            }
            Some((_, Keys::Text)) | None => (each, Vec::new(), None),
        };
        turn.extend(early);
        turn.push(mir::Statement::Set(item, read));
        turn.extend(late);
        let kept = match table {
            Some((_, keys)) => {
                let place = Box::new(mir::Place::Local(out));
                let value = Some(Box::new(kept_value));

                mir::Statement::Evaluate(mir::Expression::Put(place, Box::new(local(key)), value, keys.kind()))
            }
            None => mir::Statement::Append(mir::Place::Local(out), kept_value),
        };
        turn.push(when(equal(Type::Int, count(), local(before)), vec![kept]));
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, Box::new(local(index)), Box::new(number(1)));
        written.body.push(mir::Statement::Loop {
            condition: mir::Expression::Binary(
                mir::Binary::Less,
                Type::Int,
                Box::new(local(index)),
                Box::new(mir::Expression::Count(Box::new(local(entries)))),
            ),
            body: turn,
            step: vec![mir::Statement::Set(index, next)],
            test_first: true,
        });
        written.body.push(give(local(out)));

        Ok(())
    }

    /// Reads a tuple from a list of as many values as it has elements, each read as its element's type.
    fn read_tuple(
        &self,
        tables: &Tables,
        errors: Errors,
        elements: &[Concrete],
        from: Source<'_>,
        expected: &str,
        written: &mut Written,
    ) -> Result<(), &'static str> {
        let kinds: Vec<Type> = elements.iter().map(Concrete::kind).collect();
        let kind = Concrete::Tuple(elements.to_vec()).kind();
        let mut refused = Written { locals: Vec::new(), body: Vec::new() };
        refused.refuse(errors, expected, nothing(kind));
        let shaped = mir::Expression::Runtime("sharp_parse_kind", Type::Int, vec![local(INPUT)]);
        let unlisted = mir::Expression::Binary(mir::Binary::Less, Type::Int, Box::new(shaped), Box::new(number(3)));
        written.body.push(when(unlisted, refused.body.clone()));
        let listed = Type::List(Type::Mixed.element());
        let entries = written.local(listed);
        let asked = mir::Expression::Runtime("sharp_parse_entries", listed, vec![local(INPUT)]);
        written.body.push(mir::Statement::Set(entries, asked));
        let length = i64::try_from(kinds.len()).map_err(|_| "A `parse` of this type")?;
        let size = mir::Expression::Count(Box::new(local(entries)));
        written.body.push(mir::Statement::If {
            condition: equal(Type::Int, size, number(length)),
            then: Vec::new(),
            otherwise: refused.body,
        });
        let count = || {
            let size = |holder| Box::new(mir::Expression::Size(Box::new(errors.fields(holder))));

            mir::Expression::Binary(mir::Binary::Add, Type::Int, size(PROBLEMS), size(WALK))
        };
        let before = written.local(Type::Int);
        written.body.push(mir::Statement::Set(before, count()));
        let mut values = Vec::new();
        for (at, (element, held)) in (0..).zip(elements.iter().zip(&kinds)) {
            let reader = self.reader(tables, element, false, from)?;
            let item = written.local(*held);
            let value = mir::Expression::Index(Box::new(local(entries)), Box::new(number(at)), Type::Mixed);
            let path = mir::Expression::Join(vec![local(PATH), text(format!("[{at}]"))]);
            let read = mir::Expression::Call(reader, vec![value, path, local(PROBLEMS), local(WALK)]);
            written.body.push(mir::Statement::Set(item, read));
            values.push(local(item));
        }
        let failed = mir::Expression::Binary(mir::Binary::Less, Type::Int, Box::new(local(before)), Box::new(count()));
        written.body.push(when(failed, vec![give(nothing(kind))]));
        let class = tables.add_class(b"tuple", kinds, None);
        let values = values.into_iter().enumerate().collect();
        let tuple = mir::Expression::Initialize(Box::new(mir::Expression::Allocate(class)), class, values);
        written.body.push(give(tuple));

        Ok(())
    }

    /// Gives the `Set` in `out` of the objects the `List` in `listed` holds, where each is a key as its object.
    fn filled(
        &self,
        tables: &Tables,
        element: &Concrete,
        listed: mir::Local,
        out: mir::Local,
        written: &mut Written,
    ) -> Result<(), &'static str> {
        if !is_case_key(tables, element) {
            return Err("A `parse` of this type");
        }
        let key = element.kind();
        let index = written.local(Type::Int);
        let empty = mir::Expression::Table { key, values: mir::Element::Word, entries: Vec::new() };
        written.body.push(mir::Statement::Set(out, empty));
        written.body.push(mir::Statement::Set(index, number(0)));
        let at = mir::Expression::Index(Box::new(local(listed)), Box::new(local(index)), key);
        let put = mir::Expression::Put(Box::new(mir::Place::Local(out)), Box::new(at), None, key);
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, Box::new(local(index)), Box::new(number(1)));
        written.body.push(mir::Statement::Loop {
            condition: mir::Expression::Binary(
                mir::Binary::Less,
                Type::Int,
                Box::new(local(index)),
                Box::new(mir::Expression::Count(Box::new(local(listed)))),
            ),
            body: vec![mir::Statement::Evaluate(put)],
            step: vec![mir::Statement::Set(index, next)],
            test_first: true,
        });
        written.body.push(give(local(out)));

        Ok(())
    }

    /// Reads an enum, a family's variant, or a struct or class.
    fn read_object(
        &self,
        tables: &Tables,
        errors: Errors,
        instance: &Instance,
        nullable: bool,
        from: Source<'_>,
        expected: &str,
        written: &mut Written,
    ) -> Result<(), &'static str> {
        const UNREAD: &str = "A `parse` of this class";

        if instance.class.starts_with(b"sharp\\security\\") {
            return self.read_sealed(tables, errors, instance, from, written);
        }
        let variants = variants(tables, &instance.class);
        // A struct or a class that declares its own `parse` reads through it, with no reader of its fields.
        let declares = |template: &Declared| {
            template.kind != Kind::Enum
                && template.methods.iter().any(|method| method.name == b"parse" && method.is_static)
        };
        if variants.is_empty() && tables.templates.get(&instance.class).is_some_and(declares) {
            return self.read_declared(tables, errors, instance, expected, written);
        }
        if !variants.is_empty() {
            return self.read_family(tables, errors, instance, &variants, from, expected, written);
        }
        let template = tables.templates.get(&instance.class).ok_or(UNREAD)?;
        if template.kind == Kind::Struct && template.backed {
            return self.read_backed(tables, errors, instance, expected, written);
        }
        let info = self.info(tables, instance).ok_or(UNREAD)?;
        let already = mir::Expression::IsOf(vec![info.id], Box::new(local(INPUT)));
        let same = mir::Expression::Unboxed(Type::Object, Box::new(local(INPUT)));
        written.body.push(when(already, vec![give(same)]));
        if template.kind == Kind::Enum {
            let mut values = Vec::new();
            let cases = template.cases.iter().filter(|_| template.backed);
            for (name, value) in cases {
                let case = *info.cases.get(name).ok_or(UNREAD)?;
                let value = value.as_ref().ok_or(UNREAD)?;
                if from.text && values.is_empty() && matches!(value, mir::CaseValue::Int(_)) {
                    written.convert_text(AS_INT);
                }
                let (matches, shown) = holds_case(value);
                written.body.push(when(matches, vec![give(mir::Expression::Case(info.id, case))]));
                values.push(shown);
            }
            if nullable && !values.is_empty() {
                values.push("null".to_owned());
            }
            let expected = if values.is_empty() { expected.to_owned() } else { listed(&values) };
            written.refuse(errors, &expected, mir::Expression::Null(Type::Object));

            return Ok(());
        }

        // A backed machine with no case that holds data is read as its case's value.
        let states = case_classes(&tables.templates, instance);
        let states = states.iter().map(|(_, state)| {
            let template = tables.templates.get(&state.class)?;
            let Some(mir::Json::Value(_)) = template.json else {
                return None;
            };

            Some((self.info(tables, state)?.id, template.value.as_ref()?))
        });
        if let Some(states) = states.collect::<Option<Vec<_>>>().filter(|states| !states.is_empty()) {
            let ids = states.iter().map(|(id, _)| *id).collect();
            let already = mir::Expression::IsOf(ids, Box::new(local(INPUT)));
            let same = mir::Expression::Unboxed(Type::Object, Box::new(local(INPUT)));
            written.body.push(when(already, vec![give(same)]));
            let mut values = Vec::new();
            if from.text && states.iter().any(|(_, value)| matches!(value, mir::CaseValue::Int(_))) {
                written.convert_text(AS_INT);
            }
            for (id, value) in states {
                let (matches, shown) = holds_case(value);
                written.body.push(when(matches, vec![give(mir::Expression::Case(id, 0))]));
                values.push(shown);
            }
            if nullable {
                values.push("null".to_owned());
            }
            written.refuse(errors, &listed(&values), mir::Expression::Null(Type::Object));

            return Ok(());
        }

        self.read_fields(tables, errors, instance, template, info.id, from.text, expected, written)
    }

    /// Reads a struct, a class or an enum's case with data from an array, each field under its key.
    #[allow(clippy::too_many_arguments)]
    fn read_fields(
        &self,
        tables: &Tables,
        errors: Errors,
        instance: &Instance,
        template: &Declared,
        class: mir::ClassId,
        from_text: bool,
        expected: &str,
        written: &mut Written,
    ) -> Result<(), &'static str> {
        const UNREAD: &str = "A `parse` of this class";

        let Some(mir::Json::Object { fields, .. }) = &template.json else {
            return Err(UNREAD);
        };
        let signature = self.method_of(tables, instance, CONSTRUCTOR, Vec::new()).ok_or(UNREAD)?;
        let arguments_of_class = self.info(tables, instance).ok_or(UNREAD)?;
        let shaped = written.local(Type::Int);
        let asked = mir::Expression::Runtime("sharp_parse_kind", Type::Int, vec![local(INPUT)]);
        written.body.push(mir::Statement::Set(shaped, asked));
        let mut refused = Written { locals: Vec::new(), body: Vec::new() };
        refused.refuse(errors, expected, mir::Expression::Null(Type::Object));
        written.body.push(when(equal(Type::Int, local(shaped), number(0)), refused.body));
        let count = || mir::Expression::Size(Box::new(errors.fields(PROBLEMS)));
        let before = written.local(Type::Int);
        written.body.push(mir::Statement::Set(before, count()));

        // What the main constructor takes, by name: its type's place and its default.
        let taken: Vec<Vec<u8>> = match &template.reflected {
            Some(reflected) => reflected.parameters.iter().map(|parameter| parameter.name.clone()).collect(),
            None => {
                template.fields.iter().map(|(name, _)| name.clone()).filter(|name| !name.starts_with(b"#")).collect()
            }
        };
        let constructor = template.methods.iter().find(|method| method.name == CONSTRUCTOR);
        let types = constructor.map(|method| method.parameters.as_slice()).unwrap_or_default();
        let mut arguments = vec![None; types.len()];
        let mut writes = Vec::new();
        for mir::Member { key, held: name, omits_null, sealed } in fields {
            let position = taken.iter().take(types.len()).position(|taken| taken == name);
            let kind = match position {
                Some(position) => types.get(position),
                None => template.fields.iter().find(|(field, _)| field == name).map(|(_, kind)| kind),
            };
            let kind = kind.and_then(|kind| kind.with(&arguments_of_class.arguments)).ok_or(UNREAD)?;
            let reader = match union_of(tables, template, name) {
                Some(union) => {
                    let from = Source { sealed, text: from_text };

                    self.union_reader(tables, union, &arguments_of_class.arguments, kind.kind(), from)?
                }
                None => self.reader(tables, &kind, false, Source { sealed, text: from_text })?,
            };
            let held = written.local(kind.kind());
            let has = written.local(Type::Bool);
            let walk = written.local(Type::Object);
            let asked = vec![local(INPUT), text(key)];
            let present = mir::Expression::Runtime("sharp_parse_has", Type::Bool, asked.clone());
            let value = mir::Expression::Runtime("sharp_parse_get", Type::Mixed, asked);
            let read = mir::Expression::Call(reader, vec![value, below(key), local(PROBLEMS), local(walk)]);
            written.body.push(mir::Statement::Set(has, present));
            let then = vec![
                mir::Statement::Set(walk, errors.new_one()),
                mir::Statement::Set(held, read),
                errors.merge(PROBLEMS, errors.fields(walk), text("")),
            ];
            let default =
                position.and_then(|position| template.reflected.as_ref()?.parameters.get(position)?.default.as_ref());
            let nullable = *omits_null
                || match union_of(tables, template, name) {
                    Some(union) => union.nullable,
                    None => matches!(kind, Concrete::Nullable(_) | Concrete::Value(Type::Mixed)),
                };
            let otherwise = match default {
                Some(default) => {
                    vec![mir::Statement::Set(held, default.value(kind.kind(), &tables.classes).ok_or(UNREAD)?)]
                }
                None if position.is_none() && template.initialized.contains(name) => Vec::new(),
                None if nullable => {
                    let null = mir::Statement::Set(held, mir::Expression::Null(kind.kind()));
                    let mut statements = vec![null];
                    if position.is_none() {
                        statements.push(mir::Statement::Set(has, mir::Expression::Bool(true)));
                    }

                    statements
                }
                None => vec![errors.note(PROBLEMS, below(key), text("missing"))],
            };
            written.body.push(mir::Statement::If { condition: local(has), then, otherwise });
            match position {
                Some(position) => {
                    if let Some(argument) = arguments.get_mut(position) {
                        *argument = Some(local(held));
                    }
                }
                None => writes.push((name, has, held)),
            }
        }
        let failed = mir::Expression::Binary(mir::Binary::Less, Type::Int, Box::new(local(before)), Box::new(count()));
        let given = vec![local(INPUT), text(expected)];
        let unbuilt = mir::Expression::Runtime("sharp_parse_unbuilt", Type::Text, given);
        let refused = vec![errors.note(WALK, local(PATH), unbuilt), give(mir::Expression::Null(Type::Object))];
        written.body.push(when(failed, refused));
        let arguments =
            arguments.into_iter().collect::<Option<Vec<_>>>().ok_or("A `parse` of a class that takes a service")?;
        let built = written.local(Type::Object);
        written.body.push(mir::Statement::Set(built, mir::Expression::New(class, signature.id, arguments)));
        let info = self.info(tables, instance).ok_or(UNREAD)?;
        for (name, has, held) in writes {
            let slot = info.fields.get(name.as_slice()).ok_or(UNREAD)?.0;
            let set = mir::Expression::SetField(Box::new(local(built)), class, slot, Box::new(local(held)));
            written.body.push(when(local(has), vec![mir::Statement::Evaluate(set)]));
        }
        written.body.push(give(local(built)));

        Ok(())
    }

    /// Reads the variant of a family whose name the input holds under the tag's key.
    fn read_family(
        &self,
        tables: &Tables,
        errors: Errors,
        family: &Instance,
        variants: &[(&Vec<u8>, &Declared)],
        from: Source<'_>,
        expected: &str,
        written: &mut Written,
    ) -> Result<(), &'static str> {
        const UNREAD: &str = "A `parse` of this family";

        let tag = variants.iter().find_map(|(_, template)| match &template.json {
            Some(mir::Json::Object { tag: Some((key, _)), .. }) => Some(key.clone()),
            _ => None,
        });
        let tag = tag.ok_or(UNREAD)?;
        let shaped = written.local(Type::Int);
        let asked = mir::Expression::Runtime("sharp_parse_kind", Type::Int, vec![local(INPUT)]);
        written.body.push(mir::Statement::Set(shaped, asked));
        let readable = mir::Expression::Or(
            Box::new(equal(Type::Int, local(shaped), number(1))),
            Box::new(equal(Type::Int, local(shaped), number(3))),
        );
        let held = written.local(Type::Mixed);
        let mut inside = Vec::new();
        let asked = vec![local(INPUT), text(&tag)];
        let present = mir::Expression::Runtime("sharp_parse_has", Type::Bool, asked.clone());
        let mut missing = vec![errors.note(PROBLEMS, below(&tag), text("missing"))];
        missing.push(give(mir::Expression::Null(Type::Object)));
        inside.push(mir::Statement::If { condition: present, then: Vec::new(), otherwise: missing });
        inside.push(mir::Statement::Set(held, mir::Expression::Runtime("sharp_parse_get", Type::Mixed, asked)));
        let mut names = Vec::new();
        for (key, template) in variants {
            let Some((_, name)) = &template.variant else { continue };
            // A variant takes the family's type arguments when it declares as many.
            let taken = template.type_parameters.len() == family.arguments.len();
            let arguments = if taken { family.arguments.clone() } else { Vec::new() };
            let instance = Instance { class: (*key).clone(), arguments };
            let info = self.info(tables, &instance).ok_or(UNREAD)?;
            let is = mir::Expression::IsKind(Type::Text, Box::new(local(held)));
            let unboxed = mir::Expression::Unboxed(Type::Text, Box::new(local(held)));
            let matched = mir::Expression::And(Box::new(is), Box::new(equal(Type::Text, unboxed, text(name))));
            let constructs = template.methods.iter().any(|method| method.name == CONSTRUCTOR);
            let made = if constructs || template.kind != Kind::Union {
                let reader = self.reader(tables, &Concrete::Object(instance), false, from)?;

                mir::Expression::Call(reader, vec![local(INPUT), local(PATH), local(PROBLEMS), local(WALK)])
            } else {
                mir::Expression::Case(info.id, 0)
            };
            inside.push(when(matched, vec![give(made)]));
            names.push(String::from_utf8_lossy(name).into_owned());
        }
        let given = vec![local(held), text(listed(&names))];
        let problem = mir::Expression::Runtime("sharp_parse_problem", Type::Text, given);
        inside.push(errors.note(PROBLEMS, below(&tag), problem));
        inside.push(give(mir::Expression::Null(Type::Object)));
        written.body.push(when(readable, inside));
        written.refuse(errors, expected, mir::Expression::Null(Type::Object));

        Ok(())
    }

    /// The reader of a union, whose value is held as `kind`: the first member, in the order the field writes them,
    /// that reads the value with no problem.
    fn union_reader(
        &self,
        tables: &Tables,
        union: &Union,
        arguments: &[(Vec<u8>, Concrete)],
        kind: Type,
        from: Source<'_>,
    ) -> Result<mir::FunctionId, &'static str> {
        const UNREAD: &str = "A `parse` of a union inside another type";

        let name = format!("union {:?} {} {arguments:?} {}", union.members, union.nullable, from.text);
        if let Some(function) = tables.reflection(&name) {
            return Ok(function);
        }
        let errors = self.errors(tables).ok_or(UNREAD)?;
        let members = union.members.iter().map(|member| member.with(arguments)).collect::<Option<Vec<_>>>();
        let members = members.filter(|members| !members.is_empty()).ok_or(UNREAD)?;
        let parameters = vec![Type::Mixed, Type::Text, Type::Object, Type::Object];
        let mut written = Written { locals: parameters, body: Vec::new() };
        if union.nullable {
            let null = mir::Expression::IsNull(Box::new(local(INPUT)));
            written.body.push(when(null, vec![give(mir::Expression::Null(kind))]));
        }
        let mut names = Vec::new();
        for member in &members {
            names.push(spelled(tables, member).ok_or(UNREAD)?);
            let reader = self.reader(tables, member, false, from)?;
            let problems = written.local(Type::Object);
            let walk = written.local(Type::Object);
            let held = written.local(member.kind());
            let read = mir::Expression::Call(reader, vec![local(INPUT), local(PATH), local(problems), local(walk)]);
            written.body.push(mir::Statement::Set(problems, errors.new_one()));
            written.body.push(mir::Statement::Set(walk, errors.new_one()));
            written.body.push(mir::Statement::Set(held, read));
            let size = |holder| Box::new(mir::Expression::Size(Box::new(errors.fields(holder))));
            let found = mir::Expression::Binary(mir::Binary::Add, Type::Int, size(problems), size(walk));
            let value = match member.kind() {
                Type::Mixed => local(held),
                of if kind == Type::Mixed => mir::Expression::Boxed(of, Box::new(local(held))),
                _ => local(held),
            };
            written.body.push(when(equal(Type::Int, found, number(0)), vec![give(value)]));
        }
        names.sort();
        let mut expected = names.join("|");
        if union.nullable {
            expected = format!("({expected})?");
        }
        written.refuse(errors, &expected, nothing(kind));
        let function = tables.number_function();
        tables.keep_reflection(name, function);
        tables.write_reflection("read", function, 4, written.locals, kind, written.body);

        Ok(function)
    }

    /// Reads a value through the `parse` the type declares, whose problems stand under the path of the value.
    fn read_declared(
        &self,
        tables: &Tables,
        errors: Errors,
        instance: &Instance,
        expected: &str,
        written: &mut Written,
    ) -> Result<(), &'static str> {
        const UNREAD: &str = "A `parse` of a type that declares its own";

        let info = self.info(tables, instance).ok_or(UNREAD)?;
        let already = mir::Expression::IsOf(vec![info.id], Box::new(local(INPUT)));
        let same = mir::Expression::Unboxed(Type::Object, Box::new(local(INPUT)));
        written.body.push(when(already, vec![give(same)]));
        let parse = self.method_of(tables, instance, b"parse", Vec::new()).ok_or(UNREAD)?;
        let kind = *parse.parameters.first().ok_or(UNREAD)?;
        let error = Instance { class: b"sharp\\parseerror".to_vec(), arguments: Vec::new() };
        let case = |name: &[u8], field: &[u8]| {
            let arguments = vec![Concrete::Object(instance.clone()), Concrete::Object(error.clone())];
            let class = [b"sharp\\result\\".as_slice(), name].concat();
            let info = self.info(tables, &Instance { class, arguments })?;
            let slot = info.fields.get(field)?.0;

            Some((info.id, slot))
        };
        let ((ok, value), (err, held)) = (case(b"ok", b"value").ok_or(UNREAD)?, case(b"err", b"error").ok_or(UNREAD)?);
        let given = if kind == Type::Mixed {
            local(INPUT)
        } else {
            let mut refused = Written { locals: Vec::new(), body: Vec::new() };
            refused.refuse(errors, expected, mir::Expression::Null(Type::Object));
            let is = mir::Expression::IsKind(kind, Box::new(local(INPUT)));
            written.body.push(mir::Statement::If { condition: is, then: Vec::new(), otherwise: refused.body });

            mir::Expression::Unboxed(kind, Box::new(local(INPUT)))
        };
        let result = written.local(Type::Object);
        written.body.push(mir::Statement::Set(result, mir::Expression::Call(parse.id, vec![given])));
        let boxed = mir::Expression::Boxed(Type::Object, Box::new(local(result)));
        let fits = mir::Expression::IsOf(vec![ok], Box::new(boxed));
        let read = mir::Expression::Field(Box::new(local(result)), ok, value);
        written.body.push(when(fits, vec![give(read)]));
        let failure = mir::Expression::Field(Box::new(local(result)), err, held);
        let found = || errors.fields_of(failure.clone());
        written.body.push(errors.under(PROBLEMS, found(), local(PATH)));
        written.body.push(errors.here(WALK, found(), local(PATH)));
        written.body.push(give(mir::Expression::Null(Type::Object)));

        Ok(())
    }

    /// Reads a backed struct that declares no `parse` of its value, through its constructor, whose exception is the
    /// problem.
    fn read_backed(
        &self,
        tables: &Tables,
        errors: Errors,
        instance: &Instance,
        expected: &str,
        written: &mut Written,
    ) -> Result<(), &'static str> {
        const UNREAD: &str = "A `parse` of this backed struct";

        let info = self.info(tables, instance).ok_or(UNREAD)?;
        let already = mir::Expression::IsOf(vec![info.id], Box::new(local(INPUT)));
        let same = mir::Expression::Unboxed(Type::Object, Box::new(local(INPUT)));
        written.body.push(when(already, vec![give(same)]));
        let none = || give(mir::Expression::Null(Type::Object));
        let taken = self.method_of(tables, instance, CONSTRUCTOR, Vec::new()).ok_or(UNREAD)?;
        let kind = *taken.parameters.first().ok_or(UNREAD)?;
        let mut refused = Written { locals: Vec::new(), body: Vec::new() };
        refused.refuse(errors, expected, mir::Expression::Null(Type::Object));
        let is = mir::Expression::IsKind(kind, Box::new(local(INPUT)));
        written.body.push(mir::Statement::If { condition: is, then: Vec::new(), otherwise: refused.body });
        let built = written.local(Type::Object);
        let thrown = written.local(Type::Object);
        let unboxed = mir::Expression::Unboxed(kind, Box::new(local(INPUT)));
        let made = mir::Expression::New(info.id, taken.id, vec![unboxed]);
        let message = mir::Expression::ExceptionMessage(Box::new(local(thrown)));
        let caught = mir::Catch {
            plain: Vec::new(),
            types: Vec::new(),
            local: Some(thrown),
            body: vec![errors.note(WALK, local(PATH), message), none()],
        };
        let body = vec![mir::Statement::Set(built, made)];
        written.body.push(mir::Statement::Try { body, catches: vec![caught], finally: Vec::new() });
        written.body.push(give(local(built)));

        Ok(())
    }

    /// Reads a `Hashed`, which keeps the hash its stored form holds, or a `Secret`, which decrypts the text its stored
    /// form holds for the field `sealed` names, spec section 24. Either takes a plain value too, read as the type it
    /// holds.
    fn read_sealed(
        &self,
        tables: &Tables,
        errors: Errors,
        instance: &Instance,
        from: Source<'_>,
        written: &mut Written,
    ) -> Result<(), &'static str> {
        const UNREAD: &str = "A `parse` of this `Hashed` or `Secret`";

        let secret = instance.class == b"sharp\\security\\secret";
        let info = self.info(tables, instance).ok_or(UNREAD)?;
        let taken = self.method_of(tables, instance, CONSTRUCTOR, Vec::new()).ok_or(UNREAD)?;
        let held = self.reader(tables, instance.arguments.first().ok_or(UNREAD)?, false, from)?;
        let kind = *taken.parameters.first().ok_or(UNREAD)?;
        let already = mir::Expression::IsOf(vec![info.id], Box::new(local(INPUT)));
        let same = mir::Expression::Unboxed(Type::Object, Box::new(local(INPUT)));
        written.body.push(when(already, vec![give(same)]));
        let stored = written.local(Type::Mixed);
        let asked = vec![local(INPUT), text(if secret { "encrypted" } else { "hashed" })];
        let found = mir::Expression::Runtime("sharp_parse_sealed", Type::Mixed, asked);
        written.body.push(mir::Statement::Set(stored, found));
        let is = mir::Expression::IsKind(Type::Text, Box::new(local(stored)));
        let kept = mir::Expression::Unboxed(Type::Text, Box::new(local(stored)));
        let plain = written.local(Type::Mixed);
        written.body.push(mir::Statement::Set(plain, local(INPUT)));
        if secret {
            let none = || give(mir::Expression::Null(Type::Object));
            let refused = |problem: Vec<u8>| vec![errors.note(WALK, local(PATH), text(problem)), none()];
            let opened = if from.sealed.is_empty() {
                refused(
                    b"an encrypted Secret is read only in the field that holds it, whose name it is encrypted for"
                        .into(),
                )
            } else {
                let asked = vec![kept, text(from.sealed)];
                let open = mir::Expression::Runtime("sharp_secret_open", Type::Mixed, asked);
                let flag = |symbol| mir::Expression::Runtime(symbol, Type::Bool, Vec::new());
                let why = || Box::new(mir::Expression::Runtime("sharp_json_error", Type::Text, Vec::new()));
                let thrown = mir::Expression::Conditional(
                    Box::new(flag("sharp_json_refused")),
                    Box::new(mir::Expression::Exception(mir::Exception::InvalidOperation, why())),
                    Box::new(mir::Expression::Exception(mir::Exception::Format, why())),
                );
                let unreadable =
                    [b"the encrypted text is not one SHARP_KEYS decrypts for ".as_slice(), from.sealed].concat();
                let failed =
                    vec![when(flag("sharp_secret_unreadable"), refused(unreadable)), mir::Statement::Throw(thrown)];

                vec![mir::Statement::Set(plain, open), when(flag("sharp_json_failed"), failed)]
            };
            written.body.push(when(is, opened));
        } else {
            let slot = info.fields.get(b"hash".as_slice()).ok_or(UNREAD)?.0;
            let allocated = Box::new(mir::Expression::Allocate(info.id));
            let built = mir::Expression::Initialize(allocated, info.id, vec![(slot, kept)]);
            written.body.push(when(is, vec![give(built)]));
        }
        let count = |holder| mir::Expression::Size(Box::new(errors.fields(holder)));
        let (walked, noted) = (written.local(Type::Int), written.local(Type::Int));
        written.body.push(mir::Statement::Set(walked, count(WALK)));
        written.body.push(mir::Statement::Set(noted, count(PROBLEMS)));
        let value = written.local(kind);
        let path = mir::Expression::Join(vec![local(PATH), text(".value")]);
        let read = mir::Expression::Call(held, vec![local(plain), path, local(PROBLEMS), local(WALK)]);
        written.body.push(mir::Statement::Set(value, read));
        let made = mir::Expression::New(info.id, taken.id, vec![local(value)]);
        let unnoted = when(equal(Type::Int, count(PROBLEMS), local(noted)), vec![give(made)]);
        written.body.push(when(equal(Type::Int, count(WALK), local(walked)), vec![unnoted]));
        written.body.push(give(mir::Expression::Null(Type::Object)));

        Ok(())
    }
}

/// The union the field of the class holds, which a class it extends may declare.
fn union_of<'tables>(tables: &'tables Tables, template: &'tables Declared, field: &[u8]) -> Option<&'tables Union> {
    template.unions.iter().find(|union| union.field == field).or_else(|| {
        let base = tables.templates.get(template.base.as_ref()?)?;

        union_of(tables, base, field)
    })
}

/// The variants of the family `class`, in the order of their names.
pub(super) fn variants<'tables>(tables: &'tables Tables, class: &[u8]) -> Vec<(&'tables Vec<u8>, &'tables Declared)> {
    let below =
        |(_, template): &(&Vec<u8>, &Declared)| template.variant.as_ref().is_some_and(|(family, _)| family == class);
    let mut found: Vec<_> = tables.templates.iter().filter(below).collect();
    found.sort_by_key(|(_, template)| template.variant.as_ref().map(|(_, name)| name.clone()));

    found
}

/// The type as a problem names it.
fn spelled(tables: &Tables, kind: &Concrete) -> Option<String> {
    Some(match kind {
        Concrete::Value(Type::Int) => "int".to_owned(),
        Concrete::Value(Type::Float) => "float".to_owned(),
        Concrete::Value(Type::Bool) => "bool".to_owned(),
        Concrete::Value(Type::Text) => "string".to_owned(),
        Concrete::Value(Type::Mixed) => "Any?".to_owned(),
        Concrete::Object(instance) => {
            let template = tables.templates.get(&instance.class).or_else(|| tables.interfaces.get(&instance.class))?;

            let name = String::from_utf8_lossy(&template.name).into_owned();
            let arguments = instance.arguments.iter().map(|argument| spelled(tables, argument));
            let arguments = arguments.collect::<Option<Vec<_>>>()?;

            if arguments.is_empty() { name } else { format!("{name}<{}>", arguments.join(", ")) }
        }
        Concrete::List(element) => format!("List<{}>", spelled(tables, element)?),
        Concrete::Map(key, value) => format!("Map<{}, {}>", spelled(tables, key)?, spelled(tables, value)?),
        Concrete::Set(element) => format!("Set<{}>", spelled(tables, element)?),
        Concrete::Tuple(elements) => {
            let elements = elements.iter().map(|element| spelled(tables, element)).collect::<Option<Vec<_>>>()?;

            format!("[{}]", elements.join(", "))
        }
        Concrete::Nullable(held) => format!("{}?", spelled(tables, held)?),
        _ => return None,
    })
}

fn then(first: mir::Expression, second: mir::Expression) -> mir::Expression {
    mir::Expression::Then(Box::new(first), Box::new(second))
}

/// The class of `Result`'s case `name`, with the case's type arguments.
fn case_of(name: &[u8], arguments: &[(Vec<u8>, Concrete)]) -> Instance {
    Instance {
        class: [b"sharp\\result\\", name].concat(),
        arguments: arguments.iter().map(|(_, argument)| argument.clone()).collect(),
    }
}

/// Whether the value read is the one a case holds, and how a problem writes that value.
fn holds_case(value: &mir::CaseValue) -> (mir::Expression, String) {
    let (kind, held, shown) = match value {
        mir::CaseValue::Int(int) => (Type::Int, number(*int), int.to_string()),
        mir::CaseValue::Text(held) => (Type::Text, text(held), String::from_utf8_lossy(held).into_owned()),
    };
    let is = mir::Expression::IsKind(kind, Box::new(local(INPUT)));
    let unboxed = mir::Expression::Unboxed(kind, Box::new(local(INPUT)));

    (mir::Expression::And(Box::new(is), Box::new(equal(kind, unboxed, held))), shown)
}
