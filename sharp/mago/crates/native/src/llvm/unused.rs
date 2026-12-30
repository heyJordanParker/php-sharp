//! Works out no value that only a field nothing reads would hold.
//!
//! A class of the library holds what any program may ask of it, as an `HttpRequest` holds its form, its files and the
//! address it came from. A program is compiled whole, so the compiler sees which of those its code can reach a read of.
//! A value for any other field goes, and what is left out has no effect a program can tell: it makes something, and
//! lets it go. A value whose object ends with code of its own, or that can throw, stays.

use mago_hash::HashSet;

use super::CALLED_BY_NAME;
use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::each_written;
use super::borrow::without_site;
use super::families;
use super::moves::Moves;
use crate::mir::Binary;
use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Json;
use crate::mir::JsonRead;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::walk;
use crate::walk::Change;

/// The runtime's functions that read the request, and change nothing.
const READS: [&str; 10] = [
    "sharp_request_url",
    "sharp_request_headers",
    "sharp_request_body",
    "sharp_request_method",
    "sharp_request_remote_address",
    "sharp_request_host",
    "sharp_request_form",
    "sharp_request_file_count",
    "sharp_request_file",
    "sharp_request_file_size",
];

/// The headers a request came with, which the server read as headers.
const HEADERS: &str = "sharp_request_headers";

/// How often a value that goes may leave another one with no use.
const ROUNDS: usize = 4;

/// How many calls deep a value is followed to what it does.
const DEEPEST: usize = 4;

pub(super) fn with_used(mut program: Program) -> Program {
    if finds_by_name(&program) {
        return program;
    }
    let families = families(&program.classes);
    for _ in 0..ROUNDS {
        let read = Reached::of(&mut program, &families).with_written(&program);
        let unread = |class: ClassId, field: usize| {
            let held = &program.classes[class.0];

            held.exception.is_none() && held.late.is_empty() && !read.contains(&(families[class.0], field))
        };
        let known = Known::of(&program, &unread);
        let changed: Vec<(usize, Vec<Statement>)> =
            (0..program.functions.len()).filter_map(|id| Some((id, Drops::of(&known, id)?))).collect();
        if changed.is_empty() {
            break;
        }
        for (id, body) in changed {
            program.functions[id].body = body;
        }
    }

    program
}

/// Whether some code finds a field by its name while the program runs, as PHP's does.
pub(super) fn finds_by_name(program: &Program) -> bool {
    let mut found = false;
    for function in &program.functions {
        each_in(&function.body, &mut |node| {
            found |= match node {
                Node::Expression(
                    Expression::Runtime(symbol, ..) | Expression::Given(symbol, ..) | Expression::Mutate(symbol, ..),
                ) => CALLED_BY_NAME.contains(symbol),
                Node::Expression(Expression::Named(..) | Expression::Instance(..) | Expression::InstanceOf(..)) => true,
                Node::Statement(Statement::ForEach { site, .. }) => site.is_some(),
                _ => false,
            };
        });
    }

    found
}

/// What the program can reach from where it starts: its functions, and the fields they read.
struct Reached<'families> {
    families: &'families [usize],
    functions: Vec<bool>,
    classes: Vec<bool>,
    waiting: Vec<usize>,
    /// The family of the class, and the field.
    read: HashSet<(usize, usize)>,
    /// Whether some code writes a value as JSON, or could.
    writes: bool,
    /// Whether some code has an object for a key.
    keys: bool,
}

impl<'families> Reached<'families> {
    fn of(program: &mut Program, families: &'families [usize]) -> Self {
        let mut reached = Self {
            families,
            functions: vec![false; program.functions.len()],
            classes: vec![false; program.classes.len()],
            waiting: Vec::new(),
            read: HashSet::default(),
            writes: false,
            keys: false,
        };
        reached.runs(program.main);
        if let Some(worker) = program.worker {
            reached.runs(worker.start);
            reached.runs(worker.stop);
        }
        for (id, function) in program.functions.iter().enumerate() {
            if function.name.to_ascii_lowercase().ends_with(b"::__destruct") {
                reached.runs(FunctionId(id));
            }
        }
        loop {
            while let Some(id) = reached.waiting.pop() {
                let mut body = std::mem::take(&mut program.functions[id].body);
                walk::statements(&mut body, &mut reached);
                program.functions[id].body = body;
            }
            for (at, class) in program.classes.iter().enumerate() {
                if reached.classes[at] || class.exception.is_some() {
                    reached.runs_of(class);
                }
            }
            if reached.waiting.is_empty() {
                break;
            }
        }

        reached
    }

    fn runs(&mut self, function: FunctionId) {
        if !std::mem::replace(&mut self.functions[function.0], true) {
            self.waiting.push(function.0);
        }
    }

    fn reads(&mut self, class: ClassId, field: usize) {
        self.read.insert((self.families[class.0], field));
    }

    /// Has the methods run that code may call on an object of the class.
    fn runs_of(&mut self, class: &Class) {
        for function in class.methods.iter().flatten() {
            self.runs(*function);
        }
        if self.keys
            && let Some((equals, hash)) = class.keyed
        {
            self.runs(equals);
            self.runs(hash);
        }
        if self.writes {
            if let Some(function) = class.writes {
                self.runs(function);
            }
            for field in written_fields(class) {
                if let JsonRead::Call(function) = field {
                    self.runs(*function);
                }
            }
        }
    }
}

/// What `Json.encode` reads of an object of the class.
fn written_fields(class: &Class) -> Vec<&JsonRead> {
    match &class.json {
        Some(Json::Value(field) | Json::Secret(field)) => vec![field],
        Some(Json::Object { fields, .. }) => fields.iter().map(|member| &member.held).collect(),
        None => Vec::new(),
    }
}

impl Reached<'_> {
    /// The fields the program reads, those among them that only `Json.encode` does.
    fn with_written(self, program: &Program) -> HashSet<(usize, usize)> {
        let mut read = self.read;
        if self.writes {
            let written = Moves::of(program, self.families, &self.functions).any_type();
            for (at, class) in program.classes.iter().enumerate().filter(|(at, _)| written[*at]) {
                for field in written_fields(class) {
                    if let JsonRead::Slot(slot, _) = field {
                        read.insert((self.families[at], *slot));
                    }
                }
            }
        }

        read
    }
}

impl Change for Reached<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        match found {
            Expression::Field(_, class, field) | Expression::IsWritten(_, class, field) => self.reads(*class, *field),
            Expression::Runtime(symbol, ..) | Expression::Given(symbol, ..) | Expression::Mutate(symbol, ..) => {
                self.writes |= symbol.contains("json");
                self.keys |= symbol.starts_with("sharp_table") || symbol.starts_with("sharp_set");
            }
            Expression::Collected(..) => self.writes = true,
            Expression::Boxed(kind, _) => self.writes |= kind.may_hold_objects(),
            Expression::Table { key, .. }
            | Expression::Lookup(_, _, key, _)
            | Expression::Has(_, _, key)
            | Expression::Put(_, _, _, key)
            | Expression::Remove(_, _, key) => self.keys |= *key == Type::Object,
            _ => {}
        }

        false
    }

    fn class(&mut self, class: &mut ClassId) {
        self.classes[class.0] = true;
    }

    fn function(&mut self, function: &mut FunctionId) {
        self.runs(*function);
    }

    fn place(&mut self, place: &mut Place) {
        if let Place::Field(_, class, field) = place {
            self.reads(*class, *field);
        }
    }
}

/// How many places name each local.
struct Names(Vec<usize>);

impl Change for Names {
    fn local(&mut self, local: &mut Local) {
        self.0[local.0] += 1;
    }
}

/// What the pass knows of the program.
struct Known<'program> {
    program: &'program Program,
    unread: &'program dyn Fn(ClassId, usize) -> bool,
    /// Whether each parameter of each function is one its code has no use for.
    unneeded: Vec<Vec<bool>>,
    /// Whether every call gives the parameter the headers a request came with.
    headers: Vec<Vec<bool>>,
}

impl<'program> Known<'program> {
    fn of(program: &'program Program, unread: &'program dyn Fn(ClassId, usize) -> bool) -> Self {
        let count = program.functions.len();
        let mut unneeded: Vec<Vec<bool>> =
            program.functions.iter().map(|function| vec![true; function.parameters]).collect();
        let named: Vec<Vec<usize>> = program
            .functions
            .iter()
            .map(|function| {
                let mut names = Names(vec![0; function.locals.len()]);
                walk::statements(&mut function.body.clone(), &mut names);

                names.0
            })
            .collect();
        loop {
            let before = unneeded.clone();
            for id in 0..count {
                let mut needed = named[id].clone();
                each_passed(&program.functions[id], unread, &unneeded, &mut |local| needed[local.0] -= 1);
                for (parameter, unneeded) in unneeded[id].iter_mut().enumerate() {
                    *unneeded &= needed[parameter] == 0;
                }
            }
            if unneeded == before {
                break;
            }
        }
        let mut headers: Vec<Vec<bool>> = vec![Vec::new(); count];
        let mut calls = vec![0usize; count];
        let mut others = Others(vec![0usize; count]);
        for function in &program.functions {
            walk::statements(&mut function.body.clone(), &mut others);
            each_in(&function.body, &mut |node| {
                if let Some((called, first, values)) = called(node) {
                    let given = std::iter::repeat_n(false, first).chain(values.iter().map(is_headers));
                    calls[called.0] += 1;
                    if headers[called.0].is_empty() {
                        headers[called.0] = given.collect();
                    } else {
                        headers[called.0].iter_mut().zip(given).for_each(|(all, one)| *all &= one);
                    }
                }
            });
        }
        for class in &program.classes {
            let slots = class.methods.iter().flatten().copied();
            for function in slots.chain(class.inherited.iter().map(|(_, function)| *function)) {
                others.0[function.0] += 1;
            }
        }
        for (id, headers) in headers.iter_mut().enumerate() {
            if others.0[id] != calls[id] {
                headers.clear();
            }
            headers.resize(program.functions[id].parameters, false);
        }

        Self { program, unread, unneeded, headers }
    }

    /// Whether the value can go: it makes what no code sees, and can neither throw nor change anything.
    fn goes(&self, value: &Expression, inside: Inside<'_>) -> bool {
        let goes = |value: &Expression| self.goes(value, inside);
        match value {
            Expression::Int(_)
            | Expression::Float(_)
            | Expression::Bool(_)
            | Expression::Text(_)
            | Expression::Null(_)
            | Expression::Case(..) => true,
            Expression::Local(held) => (inside.goes)(*held),
            Expression::At(_, value)
            | Expression::Some(value)
            | Expression::IsNull(value)
            | Expression::Unary(Unary::Not, value) => goes(value),
            Expression::Conditional(one, two, three) => goes(one) && goes(two) && goes(three),
            Expression::And(one, two) | Expression::Or(one, two) => goes(one) && goes(two),
            Expression::Binary(Binary::Equal | Binary::NotEqual, Type::Text | Type::Int | Type::Bool, one, two) => {
                goes(one) && goes(two)
            }
            Expression::Runtime(symbol, _, values) => READS.contains(symbol) && values.iter().all(goes),
            Expression::List(_, values) => values.iter().all(goes),
            Expression::Call(called, values) => {
                let function = &self.program.functions[called.0];
                let gives = match function.body.as_slice() {
                    [Statement::Return(Some(value))] if !function.asynchronous && function.yields.is_none() => value,
                    _ => return false,
                };

                let goes_in = |held: Local| held.0 < function.parameters;
                let within = Inside { function: called.0, goes: &goes_in, depth: inside.depth + 1 };

                values.iter().all(goes) && inside.depth < DEEPEST && self.goes(gives, within)
            }
            Expression::New(class, constructor, values) => {
                inside.depth < DEEPEST && self.makes_alone(*class, *constructor, values, inside)
            }
            _ => false,
        }
    }

    /// Whether making the object of these values does nothing but that, and so does its end.
    fn makes_alone(&self, id: ClassId, constructor: FunctionId, values: &[Expression], inside: Inside<'_>) -> bool {
        let class = &self.program.classes[id.0];
        let function = &self.program.functions[constructor.0];
        if class.destructs || class.numbered || class.exception.is_some() {
            return false;
        }
        // It refuses headers no request can have, so none of a request's.
        if function.name == b"HttpHeaders::__construct" {
            return matches!(values, [value] if self.is_headers(value, inside.function));
        }
        let goes_in = |held: Local| held.0 < function.parameters;
        let within = Inside { function: constructor.0, goes: &goes_in, depth: inside.depth + 1 };

        values.iter().all(|value| self.goes(value, inside))
            && function.body.iter().all(|statement| match statement {
                Statement::Evaluate(value) => match without_site(value) {
                    Expression::SetField(object, _, _, value) => self.goes(object, within) && self.goes(value, within),
                    value => self.goes(value, within),
                },
                _ => false,
            })
    }

    /// Whether the value is what the server read as headers.
    fn is_headers(&self, value: &Expression, function: usize) -> bool {
        match without_site(value) {
            Expression::Runtime(symbol, ..) => *symbol == HEADERS,
            Expression::Local(local) => self.headers[function].get(local.0) == Some(&true),
            _ => false,
        }
    }
}

/// Where a value stands that may go.
#[derive(Clone, Copy)]
struct Inside<'here> {
    function: usize,
    /// Whether what a local of the function holds is a value that can go.
    goes: &'here dyn Fn(Local) -> bool,
    /// How many calls the value was followed through.
    depth: usize,
}

/// A value of the type that takes no memory.
fn nothing(kind: Type) -> Expression {
    match kind {
        Type::Int => Expression::Int(0),
        Type::Float => Expression::Float(0.0),
        Type::Bool => Expression::Bool(false),
        kind => Expression::Null(kind),
    }
}

fn is_nothing(value: &Expression) -> bool {
    match without_site(value) {
        Expression::Null(_) | Expression::Int(0) | Expression::Bool(false) => true,
        Expression::Float(value) => value.to_bits() == 0,
        _ => false,
    }
}

fn is_headers(value: &Expression) -> bool {
    matches!(without_site(value), Expression::Runtime(symbol, ..) if *symbol == HEADERS)
}

/// How often the program names each function.
struct Others(Vec<usize>);

impl Change for Others {
    fn function(&mut self, function: &mut FunctionId) {
        self.0[function.0] += 1;
    }
}

/// The function a node calls, how many of its parameters stand before the values, and the values.
fn called(node: Node<'_>) -> Option<(FunctionId, usize, &[Expression])> {
    match node {
        Node::Expression(Expression::Call(called, values)) => Some((*called, 0, values)),
        Node::Expression(Expression::New(_, called, values)) => Some((*called, 1, values)),
        _ => None,
    }
}

/// Calls `found` with each local at each place that only passes it on to a field no code reads or to a parameter no
/// code needs.
fn each_passed(
    function: &Function,
    unread: &dyn Fn(ClassId, usize) -> bool,
    unneeded: &[Vec<bool>],
    found: &mut dyn FnMut(Local),
) {
    let mut passes = |value: &Expression| {
        if let Expression::Local(local) = without_site(value) {
            found(*local);
        }
    };
    each_in(&function.body, &mut |node| {
        if let Some((called, first, values)) = called(node) {
            for (value, unneeded) in values.iter().zip(unneeded[called.0].iter().skip(first)) {
                if *unneeded {
                    passes(value);
                }
            }
        }
        match node {
            Node::Statement(Statement::Evaluate(value)) => {
                if let Expression::SetField(_, class, field, value) = without_site(value)
                    && unread(*class, *field)
                {
                    passes(value);
                }
            }
            Node::Expression(Expression::Initialize(_, class, values)) => {
                for (_, value) in values.iter().filter(|(field, _)| unread(*class, *field)) {
                    passes(value);
                }
            }
            _ => {}
        }
    });
}

/// Takes the values that go out of one function.
struct Drops<'known, 'program> {
    known: &'known Known<'program>,
    function: usize,
    /// Whether each local holds a value that can go.
    goes: Vec<bool>,
    /// Whether each local is one that code only writes, and each write can go.
    unread: Vec<bool>,
    changed: bool,
}

impl<'known, 'program> Drops<'known, 'program> {
    /// The body of the function without them, or none where all of it stays.
    fn of(known: &'known Known<'program>, id: usize) -> Option<Vec<Statement>> {
        let function = &known.program.functions[id];
        let mut body = function.body.clone();
        let mut names = Names(vec![0; function.locals.len()]);
        walk::statements(&mut body, &mut names);
        let count = function.locals.len();
        let (mut writes, mut values, mut others) = (vec![0usize; count], Vec::new(), vec![false; count]);
        let mut all = vec![0usize; count];
        each_in(&function.body, &mut |node| {
            each_written(node, &mut |local| all[local.0] += 1);
            let written = match node {
                Node::Statement(Statement::Set(local, value) | Statement::Append(Place::Local(local), value)) => {
                    Some((*local, value))
                }
                Node::Expression(Expression::Assign(local, value)) => Some((*local, &**value)),
                Node::Statement(Statement::Try { catches, .. }) => {
                    for local in catches.iter().filter_map(|catch| catch.local) {
                        others[local.0] = true;
                    }
                    None
                }
                Node::Statement(Statement::ForEach { array, key, value, .. }) => {
                    for local in [Some(*array), *key, Some(*value)].into_iter().flatten() {
                        others[local.0] = true;
                    }
                    None
                }
                _ => None,
            };
            if let Some((local, value)) = written {
                writes[local.0] += 1;
                values.push((local, value));
            }
        });
        let is_parameter = |local: usize| local < function.parameters;
        // What another holds may do something as it ends, but a text or a number does not.
        let plain = |local: usize| !function.locals[local].may_hold_objects();
        let mut goes: Vec<bool> = (0..count)
            .map(|local| plain(local) || (!is_parameter(local) && !others[local] && all[local] == writes[local]))
            .collect();
        loop {
            let kept = values.iter().position(|(local, value)| {
                let held = |held: Local| goes[held.0];

                goes[local.0] && !plain(local.0) && !known.goes(value, Inside { function: id, goes: &held, depth: 0 })
            });
            let Some(kept) = kept else {
                break;
            };
            goes[values[kept].0.0] = false;
        }
        // What a parameter that no code writes holds is the caller's too, which holds it as long.
        let is_kept = |value: &Expression| {
            matches!(without_site(value), Expression::Local(held)
                if is_parameter(held.0) && all[held.0] == 0 && !others[held.0])
        };
        let mut unread: Vec<bool> = (0..count).map(|local| names.0[local] == writes[local]).collect();
        for (local, value) in &values {
            let held = |held: Local| goes[held.0];
            unread[local.0] &= is_kept(value) || known.goes(value, Inside { function: id, goes: &held, depth: 0 });
        }
        let mut drops = Self { known, function: id, goes, unread, changed: false };
        walk::statements(&mut body, &mut drops);
        drops.statements(&mut body);

        drops.changed.then_some(body)
    }

    fn goes(&self, value: &Expression) -> bool {
        let goes = |held: Local| self.goes[held.0];

        self.known.goes(value, Inside { function: self.function, goes: &goes, depth: 0 })
    }

    /// Takes out each statement that only makes a value for a local that no code reads, or for no one.
    fn statements(&mut self, statements: &mut Vec<Statement>) {
        let before = statements.len();
        statements.retain(|statement| !match statement {
            Statement::Set(local, _) | Statement::Append(Place::Local(local), _) => self.unread[local.0],
            Statement::Evaluate(value) => match without_site(value) {
                Expression::Assign(local, _) => self.unread[local.0],
                Expression::Local(_) => true,
                value => self.goes(value),
            },
            _ => false,
        });
        self.changed |= statements.len() != before;
        for statement in statements {
            match statement {
                Statement::If { then, otherwise, .. } => {
                    self.statements(then);
                    self.statements(otherwise);
                }
                Statement::Loop { body, step, .. } => {
                    self.statements(body);
                    self.statements(step);
                }
                Statement::Try { body, catches, finally } => {
                    self.statements(body);
                    for catch in catches {
                        self.statements(&mut catch.body);
                    }
                    self.statements(finally);
                }
                Statement::Evaluate(value) => self.stores(value),
                _ => {}
            }
        }
    }

    /// Takes the value out of the statement that stores it in a field no code reads.
    fn stores(&mut self, value: &mut Expression) {
        match value {
            Expression::At(_, value) => self.stores(value),
            Expression::SetField(object, class, field, stored)
                if (self.known.unread)(*class, *field) && self.goes(stored) =>
            {
                self.changed = true;
                *value = std::mem::replace(&mut **object, Expression::Int(0));
            }
            _ => {}
        }
    }
}

impl Change for Drops<'_, '_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let (called, first, values) = match found {
            Expression::Call(called, values) => (*called, 0, values),
            Expression::New(_, called, values) => (*called, 1, values),
            Expression::Initialize(_, class, values) => {
                let before = values.len();
                values.retain(|(field, value)| !((self.known.unread)(*class, *field) && self.goes(value)));
                self.changed |= values.len() != before;

                return false;
            }
            _ => return false,
        };
        let kinds = &self.known.program.functions[called.0].locals;
        let unneeded = &self.known.unneeded[called.0];
        for ((value, unneeded), kind) in
            values.iter_mut().zip(unneeded.iter().skip(first)).zip(kinds.iter().skip(first))
        {
            if *unneeded && !is_nothing(value) && self.goes(value) {
                *value = nothing(*kind);
                self.changed = true;
            }
        }

        false
    }
}
