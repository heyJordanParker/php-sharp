//! Which fields, parameters, results and elements are never null, though a value of their type could be.
//!
//! A `string` and a `string?` are one pointer each, and so are an object and a `T?` of one. So each holder that comes or
//! goes, and each `==` of two texts, asks whether there is an object at all. Most places never hold null, and in a
//! program that is known whole its own writes say which: where nothing that can be null is written to a place, a read
//! of it gives none.
//!
//! It is a dataflow over the places alone, in no order of the statements. It starts out with no null anywhere, and
//! follows each write until nothing changes.

use crate::kinds::Kinds;
use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::walk::Node;
use crate::walk::each_in;

/// The runtime's functions that give a `string` each time, or a list of none but such.
const THERE: [&str; 64] = [
    "sharp_any_to_text",
    "sharp_base64_encode",
    "sharp_base_convert",
    "sharp_bin2hex",
    "sharp_characters",
    "sharp_command_line",
    "sharp_explode",
    "sharp_float_to_text",
    "sharp_hash_sha256",
    "sharp_implode",
    "sharp_int_format",
    "sharp_int_hex",
    "sharp_int_padded",
    "sharp_list_reversed_fields",
    "sharp_list_reversed_references",
    "sharp_list_slice_fields",
    "sharp_list_slice_references",
    "sharp_list_sorted_fields_by_floats",
    "sharp_list_sorted_fields_by_ints",
    "sharp_list_sorted_fields_by_nullables",
    "sharp_list_sorted_fields_by_texts",
    "sharp_list_sorted_references_by_floats",
    "sharp_list_sorted_references_by_ints",
    "sharp_list_sorted_references_by_nullables",
    "sharp_list_sorted_references_by_texts",
    "sharp_ltrim",
    "sharp_mb_convert_case",
    "sharp_mb_ltrim",
    "sharp_mb_rtrim",
    "sharp_mb_str_pad",
    "sharp_mb_strtolower",
    "sharp_mb_strtoupper",
    "sharp_mb_substr",
    "sharp_mb_trim",
    "sharp_mb_ucfirst",
    "sharp_number_compact_written",
    "sharp_number_of_int",
    "sharp_number_written",
    "sharp_pack_ints",
    "sharp_pack_ints_small",
    "sharp_rtrim",
    "sharp_sprintf_values",
    "sharp_str_getcsv",
    "sharp_str_pad",
    "sharp_str_repeat",
    "sharp_str_replace",
    "sharp_strtolower",
    "sharp_strtoupper",
    "sharp_strtr",
    "sharp_substr",
    "sharp_substr_from",
    "sharp_text_letter",
    "sharp_text_letters",
    "sharp_text_lines",
    "sharp_text_next_part",
    "sharp_text_of_bytes",
    "sharp_text_of_character",
    "sharp_text_part",
    "sharp_text_readable",
    "sharp_text_turned",
    "sharp_trim",
    "sharp_trim_text",
    "sharp_ucfirst",
    "sharp_zone_names",
];

/// What a list's elements, or a table's values, are, as far as it tells their places apart.
#[derive(Clone, Copy)]
enum Held {
    Text,
    Object,
    Other,
}

/// Which places can hold null.
pub(crate) struct Presence {
    is_known: bool,
    locals: Vec<Vec<bool>>,
    returns: Vec<bool>,
    pauses: Vec<bool>,
    fields: Vec<Vec<bool>>,
    /// The elements of every list, by [`Held`], and the values of every table.
    elements: [bool; 3],
    values: [bool; 3],
    changed: bool,
}

impl Presence {
    pub(crate) fn of(program: &Program) -> Self {
        let (classes, functions) = (&program.classes, &program.functions);
        let pauses: Vec<bool> =
            functions.iter().map(|function| function.asynchronous || function.yields.is_some()).collect();
        let mut presence = Self {
            is_known: crate::flat::is_known(program) && is_followed(functions),
            locals: functions.iter().map(|function| vec![false; function.locals.len()]).collect(),
            returns: pauses.clone(),
            pauses,
            fields: classes.iter().map(|class| vec![false; class.fields.len()]).collect(),
            elements: [false; 3],
            values: [false; 3],
            changed: true,
        };
        if !presence.is_known {
            return presence;
        }
        for (class, fields) in classes.iter().zip(&mut presence.fields) {
            // A read tells one that no code has written by its null.
            for unset in &class.late {
                fields[unset.field] = true;
            }
        }
        let kinds = Kinds::of(classes, functions);
        let calls = calls_back(functions, &kinds);
        let called = classes.iter().flat_map(|class| {
            let all = crate::flat::methods_of(class);
            let slots: Vec<usize> = class.methods.iter().flatten().map(|method| method.0).collect();

            all.into_iter().filter(move |method| calls || !slots.contains(method))
        });
        let worker = program.worker.as_ref().map(|worker| [worker.start.0, worker.stop.0]);
        for function in called.chain([program.main.0]).chain(worker.into_iter().flatten()) {
            presence.locals[function].fill(true);
        }
        while std::mem::take(&mut presence.changed) {
            for (at, function) in functions.iter().enumerate() {
                each_in(&function.body, &mut |node| presence.follow(at, node, classes, &kinds));
            }
        }

        presence
    }

    /// Whether the parameter of the function is never null. One that pauses holds its parameters in memory of its own.
    pub(crate) fn parameter(&self, function: usize, index: usize) -> bool {
        self.is_known && !self.pauses[function] && !self.locals[function][index]
    }

    /// Whether the field of the class is never null, once it is written.
    pub(crate) fn field(&self, class: usize, index: usize) -> bool {
        self.is_known && !self.fields[class][index]
    }

    /// Whether no element of the type is null in any list.
    pub(crate) fn element(&self, kind: Type) -> bool {
        self.is_known && !self.elements[held(kind) as usize]
    }

    fn write(changed: &mut bool, place: &mut bool, null: bool) {
        *changed |= null && !*place;
        *place |= null;
    }

    fn write_local(&mut self, at: usize, local: Local, null: bool) {
        Self::write(&mut self.changed, &mut self.locals[at][local.0], null);
    }

    /// Writes the field of each class that the code may know the object as.
    fn write_field(&mut self, classes: &[Class], class: usize, field: usize, null: bool) {
        if !null || self.fields[class][field] {
            return;
        }
        let of = &classes[class];
        for (other, fields) in classes.iter().zip(&mut self.fields) {
            let is_one = other.name == of.name || other.above.contains(&of.name) || of.above.contains(&other.name);
            if is_one && let Some(place) = fields.get_mut(field) {
                Self::write(&mut self.changed, place, true);
            }
        }
        Self::write(&mut self.changed, &mut self.fields[class][field], true);
    }

    fn write_element(&mut self, at: usize, value: &Expression, kinds: &Kinds) {
        let null = self.is_null(at, value, kinds);
        let place = kinds.kind(at, value).map_or(Held::Other, held);
        Self::write(&mut self.changed, &mut self.elements[place as usize], null);
    }

    fn write_value(&mut self, at: usize, value: &Expression, kinds: &Kinds) {
        let null = self.is_null(at, value, kinds);
        let place = kinds.kind(at, value).map_or(Held::Other, held);
        Self::write(&mut self.changed, &mut self.values[place as usize], null);
    }

    fn call(&mut self, at: usize, called: FunctionId, first: usize, arguments: &[Expression], kinds: &Kinds) {
        for (index, argument) in arguments.iter().enumerate() {
            let null = self.is_null(at, argument, kinds);
            if first + index < self.locals[called.0].len() {
                self.write_local(called.0, Local(first + index), null);
            }
        }
    }

    fn follow(&mut self, at: usize, node: Node<'_>, classes: &[Class], kinds: &Kinds) {
        match node {
            Node::Statement(Statement::Set(local, value)) => {
                let null = self.is_null(at, value, kinds);
                self.write_local(at, *local, null);
            }
            Node::Expression(Expression::Assign(local, value)) => {
                let null = self.is_null(at, value, kinds);
                self.write_local(at, *local, null);
            }
            // What leaves null in a local reads it for the last time before it is set again.
            Node::Expression(Expression::Replace(local, value)) if !matches!(**value, Expression::Null(_)) => {
                let null = self.is_null(at, value, kinds);
                self.write_local(at, *local, null);
            }
            // What is written once it is first read is null until then.
            Node::Expression(Expression::Statics(class)) => {
                for place in &mut self.fields[class.0] {
                    Self::write(&mut self.changed, place, true);
                }
            }
            Node::Expression(Expression::IsNull(value)) => {
                if let Expression::Field(_, class, field) = bare(value) {
                    self.write_field(classes, class.0, *field, true);
                }
            }
            Node::Expression(Expression::Address(local)) => self.write_local(at, *local, true),
            Node::Statement(Statement::Return(Some(value))) => {
                let null = self.is_null(at, value, kinds);
                Self::write(&mut self.changed, &mut self.returns[at], null);
            }
            Node::Statement(Statement::Append(_, value)) => self.write_element(at, value, kinds),
            Node::Expression(Expression::SetElement(_, _, value)) => self.write_element(at, value, kinds),
            Node::Expression(Expression::List(_, values) | Expression::Mutate(_, _, values, _)) => {
                for value in values {
                    self.write_element(at, value, kinds);
                }
            }
            Node::Expression(Expression::Put(_, _, Some(value), _)) => self.write_value(at, value, kinds),
            Node::Expression(Expression::Table { entries, .. }) => {
                for value in entries.iter().filter_map(|(_, value)| value.as_ref()) {
                    self.write_value(at, value, kinds);
                }
            }
            Node::Expression(Expression::Values(_, kind, _)) => {
                let place = held(*kind) as usize;
                Self::write(&mut self.changed, &mut self.elements[place], self.values[place]);
            }
            Node::Expression(Expression::Runtime(symbol, gives, _) | Expression::Given(symbol, gives, _))
                if !THERE.contains(symbol) =>
            {
                match gives {
                    Type::Table { .. } | Type::Packed(_) => self.fill(true),
                    Type::List(_) | Type::Object => self.fill(false),
                    _ => {}
                }
            }
            Node::Expression(Expression::SetField(_, class, field, value)) => {
                let null = self.is_null(at, value, kinds);
                self.write_field(classes, class.0, *field, null);
            }
            Node::Expression(Expression::Initialize(_, ClassId(class), values)) => {
                for (field, value) in values {
                    let null = self.is_null(at, value, kinds);
                    self.write_field(classes, *class, *field, null);
                }
            }
            Node::Expression(Expression::Fields(flat, _, values)) => {
                for (field, value) in values {
                    // The last place of one that can be null is of no field.
                    if *field < self.fields[flat.class].len() {
                        let null = self.is_null(at, value, kinds);
                        self.write_field(classes, flat.class, *field, null);
                    }
                }
            }
            Node::Expression(Expression::Call(called, arguments)) => self.call(at, *called, 0, arguments, kinds),
            Node::Expression(Expression::New(_, called, arguments) | Expression::Value(_, called, arguments)) => {
                self.call(at, *called, 1, arguments, kinds);
            }
            Node::Expression(Expression::Invoke(slot, _, arguments)) => {
                for class in classes {
                    if let Some(Some(method)) = class.methods.get(*slot) {
                        self.call(at, *method, 0, arguments, kinds);
                    }
                }
            }
            Node::Expression(Expression::Sorted(called, kind, _, by)) => {
                let null = self.is_null(at, by, kinds);
                self.write_local(called.0, Local(0), null);
                let null = self.elements[held(*kind) as usize];
                for index in [1, 2] {
                    self.write_local(called.0, Local(index), null);
                }
            }
            Node::Expression(Expression::Ranked(called, _, _, by)) => {
                let null = self.is_null(at, by, kinds);
                self.write_local(called.0, Local(0), null);
            }
            Node::Expression(Expression::Parallel(called, ..)) => {
                for index in 0..self.locals[called.0].len() {
                    self.write_local(called.0, Local(index), true);
                }
            }
            _ => {}
        }
    }

    /// Takes any list to have null among its elements, and any table among its values too.
    fn fill(&mut self, tables: bool) {
        for place in &mut self.elements {
            Self::write(&mut self.changed, place, true);
        }
        for place in self.values.iter_mut().filter(|_| tables) {
            Self::write(&mut self.changed, place, true);
        }
    }

    /// Whether the expression of the function can give null.
    fn is_null(&self, at: usize, expression: &Expression, kinds: &Kinds) -> bool {
        match expression {
            Expression::Local(local) | Expression::Replace(local, _) => self.locals[at][local.0],
            Expression::Assign(_, value)
            | Expression::At(_, value)
            | Expression::Then(_, value)
            | Expression::Around(_, value, _)
            | Expression::SetField(_, _, _, value)
            | Expression::SetElement(_, _, value)
            | Expression::Initialize(value, ..) => self.is_null(at, value, kinds),
            Expression::Conditional(condition, one, other) => {
                let asked = asks(condition);
                let is_there = |value: &Expression, null: bool| {
                    matches!((bare(value), asked), (Expression::Local(read), Some((local, is)))
                        if *read == local && is == null)
                };

                !is_there(one, false) && self.is_null(at, one, kinds)
                    || !is_there(other, true) && self.is_null(at, other, kinds)
            }
            Expression::Field(_, class, field) => self.fields[class.0][*field],
            Expression::Part(value, field) => match kinds.kind(at, value) {
                Some(Type::Struct(flat)) => self.fields[flat.class].get(*field).copied().unwrap_or(true),
                _ => true,
            },
            Expression::Call(called, _) => self.returns[called.0],
            Expression::Index(_, _, kind) | Expression::Take(_, _, None, kind) => self.elements[held(*kind) as usize],
            Expression::EntryValue(_, _, kind, _) => self.values[held(*kind) as usize],
            Expression::Runtime(symbol, ..) | Expression::Given(symbol, ..) => !THERE.contains(symbol),
            Expression::Int(_)
            | Expression::Float(_)
            | Expression::Bool(_)
            | Expression::Text(_)
            | Expression::Join(_)
            | Expression::IntToText(_)
            | Expression::New(..)
            | Expression::Allocate(_)
            | Expression::Case(..)
            | Expression::Copy(..)
            | Expression::Statics(_)
            | Expression::List(..)
            | Expression::ListJoin(..)
            | Expression::Sorted(..)
            | Expression::Ranked(..)
            | Expression::Table { .. }
            | Expression::EntryKey(..)
            | Expression::Keys(..)
            | Expression::Values(..)
            | Expression::Throw(..)
            | Expression::Leave(..) => false,
            _ => true,
        }
    }
}

const fn held(kind: Type) -> Held {
    match kind {
        Type::Text => Held::Text,
        Type::Object => Held::Object,
        _ => Held::Other,
    }
}

/// Whether nothing but what [`Presence`] follows writes the places of the program.
fn is_followed(functions: &[Function]) -> bool {
    let mut is_followed = true;
    for function in functions {
        each_in(&function.body, &mut |node| {
            is_followed &= !matches!(
                node,
                Node::Statement(
                    Statement::ForEach { .. }
                        | Statement::Global(_)
                        | Statement::ArraySet(..)
                        | Statement::ArrayPush(..)
                        | Statement::ArrayIncrement(..)
                ) | Node::Expression(
                    Expression::Parsed(..)
                        | Expression::Cast(..)
                        | Expression::Checked(..)
                        | Expression::Instance(..)
                        | Expression::ArrayOf(_)
                )
            );
        });
    }

    is_followed
}

/// Whether the runtime gets a function value of the program, or an object, whose methods it may call.
fn calls_back(functions: &[Function], kinds: &Kinds) -> bool {
    let mut calls = false;
    for (at, function) in functions.iter().enumerate() {
        each_in(&function.body, &mut |node| {
            if let Node::Expression(
                Expression::Runtime(_, _, values)
                | Expression::Given(_, _, values)
                | Expression::Mutate(_, _, values, _),
            ) = node
            {
                calls |= values.iter().any(|value| {
                    matches!(kinds.kind(at, value), None | Some(Type::Function(_) | Type::Object | Type::Mixed))
                });
            }
        });
    }

    calls
}

/// The local that the condition says is null, or is there, with which of the two it says.
fn asks(condition: &Expression) -> Option<(Local, bool)> {
    match condition {
        Expression::At(_, condition) => asks(condition),
        Expression::Unary(Unary::Not, condition) => asks(condition).map(|(local, null)| (local, !null)),
        Expression::IsNull(value) => match bare(value) {
            Expression::Local(local) | Expression::Assign(local, _) => Some((*local, true)),
            _ => None,
        },
        _ => None,
    }
}

fn bare(expression: &Expression) -> &Expression {
    if let Expression::At(_, value) = expression { bare(value) } else { expression }
}
