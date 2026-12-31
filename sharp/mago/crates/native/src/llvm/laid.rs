//! Lays the numbers of small objects one after the other in the list that holds the objects, as Rust's `Vec<Point>`
//! does.
//!
//! `List<Point>` holds an address for each point, and each point is an object of its own with a header. Where every
//! object a list takes is of one class whose fields are a few numbers no code writes, code can't tell an object from a
//! new one with the same numbers. The list then holds the numbers, and code that reads an element makes the object,
//! which [`scattered`](super::scattered) mostly leaves out again.
//!
//! A list goes from local to parameter, field and other list, so the pass follows each through the whole program. Every
//! place that one list can reach is one form, and one use that this doesn't know has the form stay as it was.

use std::collections::BTreeSet;

use mago_hash::HashMap;

use super::borrow;
use super::families;
use super::known;
use super::scattered::is_open;
use crate::mir::Binary;
use crate::mir::ClassId;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Numbers;
use crate::mir::Part;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

const REFERENCES: &str = "_references";
const ADDRESSES: &str = "sharp_list_addresses";
/// What the functions start with that add a value to the list a table holds under a key.
const GROUPS: &str = "sharp_table_group_";

pub(super) fn with_laid(mut program: Program) -> Program {
    let written = borrow::written(&program, &borrow::constructors(&program));
    let families = families(&program.classes);
    let kinds: Vec<Option<Numbers>> = program
        .classes
        .iter()
        .enumerate()
        .map(|(id, class)| {
            let changes = |field| written.last().is_none_or(|written| written.contains(&(id, field)));
            let numbers = class.fields.iter().all(|kind| matches!(kind, Type::Int | Type::Float));
            let is_fixed = is_open(class) && numbers && !(0..class.fields.len()).any(changes);

            Numbers::of(&class.fields).filter(|kinds| is_fixed && Element::of_numbers(kinds.count()).is_some())
        })
        .collect();
    if kinds.iter().all(Option::is_none) || super::unused::finds_by_name(&program) {
        return program;
    }
    let mut starts = Vec::with_capacity(program.functions.len());
    let mut forms = Forms::default();
    for function in &program.functions {
        starts.push(forms.above.len());
        for kind in &function.locals {
            forms.add(*kind);
        }
    }
    let returns = program.functions.iter().map(|function| forms.add(function.returns.unwrap_or(Type::Int))).collect();
    let mut fields = HashMap::default();
    for (id, class) in program.classes.iter().enumerate() {
        for (field, kind) in class.fields.iter().enumerate() {
            let form = *fields.entry((families[id], field)).or_insert_with(|| forms.add(*kind));
            forms.is_list[form] |= is_list(*kind);
            forms.is_table[form] |= holds(*kind) && !is_list(*kind);
        }
    }
    let runs = known::run_by_slot(&program);
    let mut laid = Laid { program: &program, starts, returns, fields, families: &families, runs, kinds, forms, at: 0 };
    laid.find();
    if !laid.lays() {
        return program;
    }
    let mut functions = Vec::with_capacity(program.functions.len());
    for (at, function) in program.functions.iter().enumerate() {
        laid.at = at;
        functions.push(laid.function(function.clone()));
    }
    let mut classes = program.classes.clone();
    for (id, class) in classes.iter_mut().enumerate() {
        for (field, kind) in class.fields.iter_mut().enumerate() {
            let form = laid.fields[&(families[id], field)];
            laid.retype(form, kind);
        }
    }
    program.functions = functions;
    program.classes = classes;

    program
}

const fn is_list(kind: Type) -> bool {
    matches!(kind, Type::List(Element::Counted))
}

/// Whether a value of the type is a list, or a table of what may be lists.
const fn holds(kind: Type) -> bool {
    is_list(kind) || matches!(kind, Type::Table { values: Element::Counted, .. })
}

/// Whether the pass follows values of the type.
const fn is_followed(kind: Type) -> bool {
    holds(kind) || matches!(kind, Type::Object | Type::Tuple(_))
}

/// The classes that the objects at a place are of.
#[derive(Clone, Copy, PartialEq)]
enum Of {
    None,
    One(ClassId),
    Many,
}

/// The places that hold the same lists, tables or objects, as sets of them. Each set names the one of what its lists or
/// tables hold.
#[derive(Default)]
struct Forms {
    above: Vec<usize>,
    elements: Vec<Option<usize>>,
    of: Vec<Of>,
    is_list: Vec<bool>,
    is_table: Vec<bool>,
    /// Whether some code holds the lists in a way the pass doesn't know.
    is_other: Vec<bool>,
}

impl Forms {
    fn add(&mut self, kind: Type) -> usize {
        self.above.push(self.above.len());
        self.elements.push(None);
        self.of.push(Of::None);
        self.is_list.push(is_list(kind));
        self.is_table.push(holds(kind) && !is_list(kind));
        self.is_other.push(false);

        self.above.len() - 1
    }

    fn find(&self, mut form: usize) -> usize {
        while self.above[form] != form {
            form = self.above[form];
        }

        form
    }

    /// The form of what the lists hold, which is of the type.
    fn element(&mut self, form: usize, kind: Type) -> usize {
        let form = self.find(form);
        let element = match self.elements[form] {
            Some(element) => self.find(element),
            None => {
                let element = self.add(kind);
                self.elements[form] = Some(element);
                if self.is_other[form] {
                    self.leave(element);
                }
                element
            }
        };
        self.is_list[element] |= is_list(kind);
        self.is_table[element] |= holds(kind) && !is_list(kind);

        element
    }

    /// Notes that the form holds what the pass knows nothing of.
    fn leave(&mut self, form: usize) {
        let form = self.find(form);
        self.of[form] = Of::Many;
        if !std::mem::replace(&mut self.is_other[form], true)
            && let Some(element) = self.elements[form]
        {
            self.leave(element);
        }
    }

    fn join(&mut self, one: usize, two: usize) {
        let (one, two) = (self.find(one), self.find(two));
        if one == two {
            return;
        }
        // The longer a chain, the more often each place in it is looked up.
        self.above[two] = one;
        self.is_list[one] |= self.is_list[two];
        self.is_table[one] |= self.is_table[two];
        self.of[one] = match (self.of[one], self.of[two]) {
            (Of::None, of) | (of, Of::None) => of,
            (Of::One(class), Of::One(other)) if class == other => Of::One(class),
            _ => Of::Many,
        };
        let is_other = self.is_other[one] || self.is_other[two];
        self.is_other[one] = false;
        match (self.elements[one], self.elements[two]) {
            (Some(own), Some(other)) => self.join(own, other),
            (None, other) => self.elements[one] = other,
            _ => {}
        }
        if is_other {
            self.leave(one);
        }
    }
}

/// How a list lays the objects of a class.
#[derive(Clone, Copy)]
struct Shape {
    class: ClassId,
    kinds: Numbers,
    element: Element,
}

struct Laid<'program> {
    program: &'program Program,
    /// The form of the first local of each function. Those of the others follow it.
    starts: Vec<usize>,
    returns: Vec<usize>,
    /// The form of each field of a family of classes.
    fields: HashMap<(usize, usize), usize>,
    families: &'program [usize],
    runs: Vec<BTreeSet<usize>>,
    /// The numbers of an object of each class that a list may lay.
    kinds: Vec<Option<Numbers>>,
    forms: Forms,
    /// The function the pass looks at.
    at: usize,
}

/// Follows each value that an expression or a statement works out in a way the pass doesn't know.
struct Others<'all, 'program> {
    laid: &'all mut Laid<'program>,
    inside: bool,
}

impl Change for Others<'_, '_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        if std::mem::replace(&mut self.inside, true) {
            let form = self.laid.value(found);
            self.laid.leaves(form);

            return true;
        }

        false
    }

    fn local(&mut self, local: &mut Local) {
        let form = self.laid.local(*local);
        self.laid.forms.leave(form);
    }

    fn place(&mut self, place: &mut Place) {
        let form = self.laid.place(place);
        self.laid.leaves(form);
    }
}

impl Laid<'_> {
    fn local(&self, local: Local) -> usize {
        self.starts[self.at] + local.0
    }

    fn kind(&self, local: Local) -> Type {
        self.program.functions[self.at].locals[local.0]
    }

    /// Follows every value of the program.
    fn find(&mut self) {
        let program = self.program;
        let mut starts = started(program);
        let mut reached = self::reached(program, &self.runs, starts.clone());
        let shows = program.worker.is_some() || reached.iter().any(|at| shows_objects(&program.functions[*at]));
        if shows {
            starts.extend(program.classes.iter().filter_map(|class| class.writes).map(|function| function.0));
            reached = self::reached(program, &self.runs, starts.clone());
        }
        for function in starts {
            self.leaves_function(function);
        }
        if shows {
            let fields: Vec<usize> = self.fields.values().copied().collect();
            for field in fields {
                self.forms.leave(field);
            }
        }
        for at in reached {
            self.at = at;
            self.statements(&program.functions[at].body);
        }
    }

    fn leaves_function(&mut self, function: usize) {
        for parameter in 0..self.program.functions[function].parameters {
            self.forms.leave(self.starts[function] + parameter);
        }
        self.forms.leave(self.returns[function]);
    }

    /// Whether some list lays its objects.
    fn lays(&self) -> bool {
        (0..self.forms.above.len()).any(|form| self.shape(form).is_some())
    }

    /// Has a list or a table that code holds in some other way stay as it is.
    fn leaves(&mut self, form: Option<usize>) {
        if let Some(form) = form.map(|form| self.forms.find(form))
            && (self.forms.is_list[form] || self.forms.is_table[form])
        {
            self.forms.leave(form);
        }
    }

    /// Has the place take the value.
    fn takes(&mut self, form: usize, value: Option<usize>) {
        match value {
            Some(value) => self.forms.join(form, value),
            None => self.forms.leave(form),
        }
    }

    /// Has the place of the type take what the expression gives.
    fn gives(&mut self, kind: Type, form: usize, value: &Expression) {
        let value = self.value(value);
        if is_followed(kind) {
            self.takes(form, value);
        } else {
            self.leaves(value);
        }
    }

    fn statements(&mut self, statements: &[Statement]) {
        for statement in statements {
            self.statement(statement);
        }
    }

    fn statement(&mut self, statement: &Statement) {
        match statement {
            Statement::Line(_)
            | Statement::Break(_)
            | Statement::Continue(_)
            | Statement::Label(_)
            | Statement::Goto(_)
            | Statement::Instance
            | Statement::Shown(_)
            | Statement::End(_)
            | Statement::Return(None) => {}
            Statement::Set(local, value) => self.gives(self.kind(*local), self.local(*local), value),
            Statement::Evaluate(value) => match borrow::without_site(value) {
                Expression::SetElement(place, index, value) => {
                    self.reads(index);
                    self.puts(place, value);
                }
                _ => {
                    self.value(value);
                }
            },
            Statement::Append(place, value) => self.puts(place, value),
            Statement::Return(Some(value)) => {
                let function = &self.program.functions[self.at];
                let kind = function.returns.unwrap_or(Type::Int);
                if function.asynchronous || function.yields.is_some() {
                    self.reads(value);
                    self.forms.leave(self.returns[self.at]);
                } else {
                    self.gives(kind, self.returns[self.at], value);
                }
            }
            Statement::If { condition, then, otherwise } => {
                self.reads(condition);
                self.statements(then);
                self.statements(otherwise);
            }
            Statement::Loop { condition, body, step, .. } => {
                self.reads(condition);
                self.statements(body);
                self.statements(step);
            }
            Statement::Try { body, catches, finally } => {
                self.statements(body);
                for catch in catches {
                    if let Some(local) = catch.local {
                        self.forms.leave(self.local(local));
                    }
                    self.statements(&catch.body);
                }
                self.statements(finally);
            }
            Statement::ForEach { array, key, value, body, .. } => {
                for local in [Some(*array), *key, Some(*value)].into_iter().flatten() {
                    self.forms.leave(self.local(local));
                }
                self.statements(body);
            }
            Statement::WriteLine(parts) | Statement::Respond(parts) => {
                for part in parts {
                    if let Part::Int(value) | Part::Value(value) = part {
                        self.reads(value);
                    }
                }
            }
            other => {
                let mut other = other.clone();
                walk::statements(std::slice::from_mut(&mut other), &mut Others { laid: self, inside: true });
            }
        }
    }

    /// Has the list at the place take the value as an element.
    fn puts(&mut self, place: &Place, value: &Expression) {
        let list = self.place(place);
        let value = self.value(value);
        match list {
            Some(list) => {
                let element = self.forms.element(list, Type::Object);
                self.takes(element, value);
            }
            None => self.leaves(value),
        }
    }

    /// Follows an expression that code does nothing with that the pass knows.
    fn reads(&mut self, value: &Expression) {
        let form = self.value(value);
        self.leaves(form);
    }

    /// The form of what the place holds.
    fn place(&mut self, place: &Place) -> Option<usize> {
        match place {
            Place::Local(local) => is_followed(self.kind(*local)).then(|| self.local(*local)),
            Place::Field(object, class, field) => {
                self.value(object);

                self.field(*class, *field)
            }
            Place::Element(outer, index) => {
                self.reads(index);
                let outer = self.place(outer)?;

                Some(self.forms.element(outer, Type::List(Element::Counted)))
            }
        }
    }

    fn field(&self, class: ClassId, field: usize) -> Option<usize> {
        let kind = self.program.classes[class.0].fields[field];

        is_followed(kind).then(|| self.fields[&(self.families[class.0], field)])
    }

    /// Has the function take the arguments, and gives the form of what it gives.
    fn call(&mut self, function: usize, given: &[Option<usize>]) -> Option<usize> {
        let called = &self.program.functions[function];
        for (at, given) in given.iter().enumerate() {
            match called.locals.get(at) {
                Some(kind) if at < called.parameters && is_followed(*kind) => {
                    self.takes(self.starts[function] + at, *given);
                }
                _ => self.leaves(*given),
            }
        }
        let is_plain = !called.asynchronous && called.yields.is_none();

        (is_plain && called.returns.is_some_and(is_followed)).then(|| self.returns[function])
    }

    /// Follows the expression, and gives the form of what it gives. None for a value the pass does not follow, or knows
    /// nothing of.
    fn value(&mut self, value: &Expression) -> Option<usize> {
        match value {
            Expression::At(_, value) | Expression::Called(_, value) | Expression::Gave(_, value) => self.value(value),
            Expression::Local(local) => is_followed(self.kind(*local)).then(|| self.local(*local)),
            Expression::Assign(local, value) | Expression::Replace(local, value) => {
                self.gives(self.kind(*local), self.local(*local), value);

                is_followed(self.kind(*local)).then(|| self.local(*local))
            }
            Expression::Then(first, second) => {
                self.value(first);

                self.value(second)
            }
            Expression::Conditional(condition, then, otherwise) => {
                self.reads(condition);
                let (one, two) = (self.value(then), self.value(otherwise));
                match (one, two) {
                    (Some(one), Some(two)) => {
                        self.forms.join(one, two);
                        return Some(one);
                    }
                    (one, two) => {
                        self.leaves(one);
                        self.leaves(two);
                    }
                }

                None
            }
            Expression::Throw(value, kind) => {
                self.reads(value);

                is_followed(*kind).then(|| self.forms.add(*kind))
            }
            Expression::Leave(statement, kind) => {
                self.statement(statement);

                is_followed(*kind).then(|| self.forms.add(*kind))
            }
            // A list whose elements may be null holds values of any type, so none of these ever becomes an element.
            Expression::Null(kind) => is_followed(*kind).then(|| self.forms.add(*kind)),
            Expression::Field(object, class, field) => {
                self.value(object);

                self.field(*class, *field)
            }
            Expression::SetField(object, class, field, value) => {
                self.value(object);
                match self.field(*class, *field) {
                    Some(form) => {
                        let value = self.value(value);
                        self.takes(form, value);

                        Some(form)
                    }
                    None => {
                        self.reads(value);

                        None
                    }
                }
            }
            Expression::Allocate(class) => {
                let form = self.forms.add(Type::Object);
                self.forms.of[form] = Of::One(*class);

                Some(form)
            }
            Expression::Initialize(object, class, values) => {
                let form = self.value(object);
                for (field, value) in values {
                    match self.field(*class, *field) {
                        Some(form) => {
                            let value = self.value(value);
                            self.takes(form, value);
                        }
                        None => self.reads(value),
                    }
                }

                form
            }
            Expression::New(_, function, given) => {
                let given: Vec<_> = std::iter::once(None).chain(given.iter().map(|given| self.value(given))).collect();
                self.call(function.0, &given);

                None
            }
            Expression::Call(function, given) => {
                let given: Vec<_> = given.iter().map(|given| self.value(given)).collect();

                self.call(function.0, &given)
            }
            Expression::Invoke(slot, returns, given) => {
                let given: Vec<_> = given.iter().map(|given| self.value(given)).collect();
                let runs = self.runs.get(*slot).cloned().unwrap_or_default();
                let form = returns.filter(|kind| is_followed(*kind)).map(|kind| self.forms.add(kind));
                if runs.is_empty() {
                    for given in given {
                        self.leaves(given);
                    }
                } else {
                    for function in runs {
                        let made = self.call(function, &given);
                        if let Some(form) = form {
                            self.takes(form, made);
                        }
                    }
                }

                form
            }
            Expression::Parallel(function, given, count) => {
                let mut given: Vec<_> = given.iter().map(|given| self.value(given)).collect();
                given.push(None);
                self.reads(count);
                self.call(function.0, &given);
                self.forms.leave(self.returns[function.0]);

                None
            }
            Expression::List(Element::Counted, values) => {
                let form = self.forms.add(Type::List(Element::Counted));
                for value in values {
                    let value = self.value(value);
                    let element = self.forms.element(form, Type::Object);
                    self.takes(element, value);
                }

                Some(form)
            }
            Expression::Index(list, index, kind)
            | Expression::Held(list, index, kind)
            | Expression::Find(list, index, kind) => {
                let list = self.value(list);
                self.reads(index);

                list.filter(|_| is_followed(*kind)).map(|list| self.forms.element(list, *kind))
            }
            Expression::Table { values: Element::Counted, key, entries } => {
                let form = self.forms.add(Type::Table { text: *key == Type::Text, values: Element::Counted });
                for (key, value) in entries {
                    self.reads(key);
                    if let Some(value) = value {
                        let value = self.value(value);
                        let element = self.forms.element(form, Type::Object);
                        self.takes(element, value);
                    }
                }

                Some(form)
            }
            Expression::Lookup(table, key, _, kind) => {
                let table = self.value(table);
                self.reads(key);

                table.filter(|_| is_followed(*kind)).map(|table| self.forms.element(table, *kind))
            }
            Expression::EntryValue(table, _, kind) => {
                let table = self.value(table);

                table.filter(|_| is_followed(*kind)).map(|table| self.forms.element(table, *kind))
            }
            Expression::Values(table, kind) => {
                let table = self.value(table);
                let form = self.forms.add(Type::List(Element::Counted));
                if holds(*kind)
                    && let Some(table) = table
                {
                    let (own, other) = (self.forms.element(form, *kind), self.forms.element(table, *kind));
                    self.forms.join(own, other);
                } else {
                    // The runtime makes the list of the objects.
                    self.forms.leave(form);
                }

                is_list(Type::List(kind.element())).then_some(form)
            }
            Expression::Put(place, key, value, _) => {
                let table = self.place(place);
                self.reads(key);
                let value = value.as_ref().map(|value| self.value(value));
                match (table, value) {
                    (Some(table), Some(value)) => {
                        let element = self.forms.element(table, Type::Object);
                        self.takes(element, value);

                        Some(element)
                    }
                    (_, value) => {
                        self.leaves(value.flatten());

                        None
                    }
                }
            }
            Expression::Remove(table, key, _) => {
                self.place(table);
                self.reads(key);

                None
            }
            Expression::NextEntry(table, _) => {
                self.value(table);

                None
            }
            Expression::EntryKey(table, _, kind) => {
                self.value(table);

                is_followed(*kind).then(|| {
                    let form = self.forms.add(*kind);
                    self.forms.leave(form);
                    form
                })
            }
            Expression::Has(table, key, _) => {
                self.value(table);
                self.reads(key);

                None
            }
            Expression::Count(list) | Expression::IsNull(list) | Expression::Size(list) | Expression::Keys(list, _) => {
                self.value(list);

                None
            }
            Expression::ListJoin(Element::Counted, one, two) => {
                let (one, two) = (self.value(one), self.value(two));
                match (one, two) {
                    (Some(one), Some(two)) => {
                        self.forms.join(one, two);
                        Some(one)
                    }
                    (one, two) => {
                        self.leaves(one);
                        self.leaves(two);
                        None
                    }
                }
            }
            Expression::Mutate(symbol, place, given, returns) => self.changes(symbol, place, given, *returns),
            Expression::Runtime(symbol, kind, given) => self.runs(symbol, *kind, given),
            Expression::Around(before, value, after) => {
                self.statements(before);
                let form = self.value(value);
                self.statements(after);

                form
            }
            other => {
                let mut other = other.clone();
                walk::expression(&mut other, &mut Others { laid: self, inside: false });

                None
            }
        }
    }

    /// As [`Self::value`], of a function of sharp/runtime that changes the list at the place.
    fn changes(&mut self, symbol: &str, place: &Place, given: &[Expression], returns: Option<Type>) -> Option<usize> {
        let list = self.place(place);
        let values: Vec<_> = given.iter().map(|given| self.value(given)).collect();
        match (symbol.strip_suffix(REFERENCES), list, values.as_slice()) {
            (Some("sharp_list_remove_at"), Some(list), [_]) => {
                returns.filter(|kind| is_followed(*kind)).map(|kind| self.forms.element(list, kind))
            }
            (Some("sharp_list_insert"), Some(list), [_, value]) => {
                let element = self.forms.element(list, Type::Object);
                self.takes(element, *value);

                None
            }
            (Some("sharp_list_extend"), Some(list), [more]) => {
                self.takes(list, *more);

                None
            }
            (Some("sharp_list_clear" | "sharp_list_fit"), Some(_), []) => None,
            _ if symbol.strip_suffix("word_reference").or(symbol.strip_suffix("text_reference")) == Some(GROUPS)
                && let (Some(table), [None, value]) = (list, values.as_slice()) =>
            {
                let list = self.forms.element(table, Type::List(Element::Counted));
                let element = self.forms.element(list, Type::Object);
                self.takes(element, *value);

                None
            }
            (Some("sharp_list_next_chunk" | "sharp_list_next_window"), None, [Some(cut), None, before]) => {
                self.takes(*cut, *before);

                Some(*cut)
            }
            _ => {
                self.leaves(list);
                for value in values {
                    self.leaves(value);
                }

                None
            }
        }
    }

    /// As [`Self::value`], of a function of sharp/runtime that only reads what it takes.
    fn runs(&mut self, symbol: &str, kind: Type, given: &[Expression]) -> Option<usize> {
        let values: Vec<_> = given.iter().map(|given| self.value(given)).collect();
        if symbol == ADDRESSES {
            return None;
        }
        if is_list(kind) && makes(symbol) {
            return Some(self.forms.add(kind));
        }
        let (own, others) = match values.split_first() {
            Some((Some(list), others)) if is_list(kind) && gives_its_own(symbol) => (Some(*list), others),
            _ => (None, values.as_slice()),
        };
        for other in others {
            self.leaves(*other);
        }

        own
    }

    /// How the lists of the form lay their objects, where they do.
    fn shape(&self, form: usize) -> Option<Shape> {
        let form = self.forms.find(form);
        if !self.forms.is_list[form] || self.forms.is_table[form] || self.forms.is_other[form] {
            return None;
        }
        let element = self.forms.find(self.forms.elements[form]?);
        let Of::One(class) = self.forms.of[element] else {
            return None;
        };
        let kinds = self.kinds[class.0]?;

        Some(Shape { class, kinds, element: Element::of_numbers(kinds.count())? })
    }

    fn retype(&self, form: usize, kind: &mut Type) {
        if is_list(*kind)
            && let Some(shape) = self.shape(form)
        {
            *kind = Type::List(shape.element);
        }
    }

    /// The function with the lists it holds laid as their forms say.
    fn function(&self, mut function: Function) -> Function {
        let mut writes = Writes { laid: self, locals: std::mem::take(&mut function.locals) };
        writes.statements(&mut function.body);
        function.locals = writes.locals;
        for (at, kind) in self.program.functions[self.at].locals.iter().enumerate() {
            let mut kind = *kind;
            self.retype(self.starts[self.at] + at, &mut kind);
            function.locals[at] = kind;
        }
        if let Some(kind) = &mut function.returns {
            self.retype(self.returns[self.at], kind);
        }

        function
    }

    /// The form of what the expression gives, as [`Self::value`] found it. None for a new list.
    fn form(&self, value: &Expression) -> Option<usize> {
        match value {
            Expression::At(_, value)
            | Expression::Called(_, value)
            | Expression::Gave(_, value)
            | Expression::Then(_, value)
            | Expression::Around(_, value, _) => self.form(value),
            Expression::Local(local) | Expression::Assign(local, _) | Expression::Replace(local, _) => {
                self.starts.get(self.at).map(|start| start + local.0)
            }
            Expression::Conditional(_, one, two) | Expression::ListJoin(_, one, two) => {
                self.form(one).or_else(|| self.form(two))
            }
            Expression::Field(_, class, field) | Expression::SetField(_, class, field, _) => self.field(*class, *field),
            Expression::Call(function, _) => Some(self.returns[function.0]),
            Expression::Invoke(slot, ..) => self.runs.get(*slot)?.first().map(|function| self.returns[*function]),
            Expression::Index(list, ..)
            | Expression::Held(list, ..)
            | Expression::Find(list, ..)
            | Expression::Lookup(list, ..)
            | Expression::EntryValue(list, ..) => self.held_by(self.form(list)?),
            Expression::Put(place, ..) => self.held_by(self.form_of(place)?),
            Expression::Mutate(symbol, place, given, _) => match symbol.strip_suffix(REFERENCES)? {
                "sharp_list_remove_at" => self.held_by(self.form_of(place)?),
                "sharp_list_next_chunk" | "sharp_list_next_window" => self.form(given.first()?),
                _ => None,
            },
            Expression::Runtime(symbol, _, given) if gives_its_own(symbol) => self.form(given.first()?),
            _ => None,
        }
    }

    fn held_by(&self, list: usize) -> Option<usize> {
        self.forms.elements[self.forms.find(list)]
    }

    fn form_of(&self, place: &Place) -> Option<usize> {
        match place {
            Place::Local(local) => Some(self.starts[self.at] + local.0),
            Place::Field(_, class, field) => self.field(*class, *field),
            Place::Element(outer, _) => self.held_by(self.form_of(outer)?),
        }
    }
}

/// The functions that code outside of the program's own runs.
fn started(program: &Program) -> Vec<usize> {
    let by_key = program.classes.iter().filter_map(|class| class.keyed).flat_map(|keyed| [keyed.0, keyed.1]);
    let by_thread = program.worker.iter().flat_map(|worker| [worker.start, worker.stop]);

    by_key.chain(by_thread).chain([program.main]).map(|function| function.0).collect()
}

/// The functions that these can run, themselves or through others. No other one ever runs.
fn reached(program: &Program, runs: &[BTreeSet<usize>], starts: Vec<usize>) -> BTreeSet<usize> {
    let mut reached: BTreeSet<usize> = starts.iter().copied().collect();
    let mut waiting = starts;
    while let Some(at) = waiting.pop() {
        let mut calls = Vec::new();
        borrow::each_in(&program.functions[at].body, &mut |node| match node {
            borrow::Node::Expression(
                Expression::Call(called, _) | Expression::New(_, called, _) | Expression::Parallel(called, ..),
            ) => calls.push(called.0),
            borrow::Node::Expression(Expression::Invoke(slot, ..)) => {
                calls.extend(runs.get(*slot).into_iter().flatten());
            }
            _ => {}
        });
        waiting.extend(calls.into_iter().filter(|called| reached.insert(*called)));
    }

    reached
}

/// Whether code of the program that runs hands an object to code that sees a value of any type.
pub(super) fn shows(program: &Program) -> bool {
    let reached = self::reached(program, &known::run_by_slot(program), started(program));

    program.worker.is_some() || reached.iter().any(|at| shows_objects(&program.functions[*at]))
}

/// Whether some code of the function may look at the fields of an object it knows no class of.
fn shows_objects(function: &Function) -> bool {
    let mut shows = false;
    borrow::each_in(&function.body, &mut |node| {
        shows |= match node {
            borrow::Node::Expression(
                Expression::Runtime(symbol, ..) | Expression::Given(symbol, ..) | Expression::Mutate(symbol, ..),
            ) => symbol.contains("json"),
            borrow::Node::Expression(
                Expression::Collected(..) | Expression::TypedJson(..) | Expression::Parsed(..) | Expression::Copy(..),
            ) => true,
            borrow::Node::Expression(Expression::Boxed(kind, _)) => {
                !matches!(kind, Type::Int | Type::Float | Type::Bool | Type::Text)
            }
            _ => false,
        };
    });

    shows
}

/// Whether the function of sharp/runtime makes a list with nothing in it.
fn makes(symbol: &str) -> bool {
    matches!(
        symbol,
        "sharp_list_room_references"
            | "sharp_list_most_references"
            | "sharp_list_counted_references"
            | "sharp_list_some_references"
    )
}

/// Whether the function of sharp/runtime gives a list of elements of the first list it takes.
fn gives_its_own(symbol: &str) -> bool {
    matches!(
        symbol,
        "sharp_list_reversed_references" | "sharp_list_reversed_last_references" | "sharp_list_slice_references"
    ) || symbol.starts_with("sharp_list_sorted_references_by_")
        || symbol.starts_with("sharp_list_sorted_last_references_by_")
}

/// The function of sharp/runtime that does for the element what the one of the symbol does for objects.
fn widened(symbol: &str, element: Element) -> Option<&'static str> {
    macro_rules! named {
        ($($own:literal $(| $other:literal)? => $two:literal $three:literal $four:literal,)*) => {
            match (symbol, element) {
                $(
                    ($own $(| $other)?, Element::Two) => Some($two),
                    ($own $(| $other)?, Element::Three) => Some($three),
                    ($own $(| $other)?, Element::Four) => Some($four),
                )*
                _ => None,
            }
        };
    }

    named! {
        "sharp_list_room_references" => "sharp_list_room_twos" "sharp_list_room_threes" "sharp_list_room_fours",
        "sharp_list_most_references" => "sharp_list_most_twos" "sharp_list_most_threes" "sharp_list_most_fours",
        "sharp_list_counted_references" => "sharp_list_counted_twos" "sharp_list_counted_threes" "sharp_list_counted_fours",
        "sharp_list_some_references" => "sharp_list_some_twos" "sharp_list_some_threes" "sharp_list_some_fours",
        "sharp_list_fit_references" => "sharp_list_fit_twos" "sharp_list_fit_threes" "sharp_list_fit_fours",
        "sharp_list_clear_references" => "sharp_list_clear_twos" "sharp_list_clear_threes" "sharp_list_clear_fours",
        "sharp_list_remove_at_references" => "sharp_list_remove_at_twos" "sharp_list_remove_at_threes" "sharp_list_remove_at_fours",
        "sharp_list_insert_references" => "sharp_list_insert_twos" "sharp_list_insert_threes" "sharp_list_insert_fours",
        "sharp_list_extend_references" => "sharp_list_extend_twos" "sharp_list_extend_threes" "sharp_list_extend_fours",
        "sharp_list_slice_references" => "sharp_list_slice_twos" "sharp_list_slice_threes" "sharp_list_slice_fours",
        "sharp_list_next_chunk_references" => "sharp_list_next_chunk_twos" "sharp_list_next_chunk_threes" "sharp_list_next_chunk_fours",
        "sharp_list_next_window_references" => "sharp_list_next_window_twos" "sharp_list_next_window_threes" "sharp_list_next_window_fours",
        "sharp_list_reversed_references" | "sharp_list_reversed_last_references" => "sharp_list_reversed_twos" "sharp_list_reversed_threes" "sharp_list_reversed_fours",
        "sharp_list_sorted_references_by_ints" | "sharp_list_sorted_last_references_by_ints" => "sharp_list_sorted_twos_by_ints" "sharp_list_sorted_threes_by_ints" "sharp_list_sorted_fours_by_ints",
        "sharp_list_sorted_references_by_floats" | "sharp_list_sorted_last_references_by_floats" => "sharp_list_sorted_twos_by_floats" "sharp_list_sorted_threes_by_floats" "sharp_list_sorted_fours_by_floats",
        "sharp_list_sorted_references_by_texts" | "sharp_list_sorted_last_references_by_texts" => "sharp_list_sorted_twos_by_texts" "sharp_list_sorted_threes_by_texts" "sharp_list_sorted_fours_by_texts",
        "sharp_list_sorted_references_by_nullables" | "sharp_list_sorted_last_references_by_nullables" => "sharp_list_sorted_twos_by_nullables" "sharp_list_sorted_threes_by_nullables" "sharp_list_sorted_fours_by_nullables",
        "sharp_table_group_word_reference" => "sharp_table_group_word_two" "sharp_table_group_word_three" "sharp_table_group_word_four",
        "sharp_table_group_text_reference" => "sharp_table_group_text_two" "sharp_table_group_text_three" "sharp_table_group_text_four",
        "sharp_list_addresses" => "sharp_list_addresses_twos" "sharp_list_addresses_threes" "sharp_list_addresses_fours",
    }
}

/// Writes one function for the lists as they are laid.
struct Writes<'all, 'program> {
    laid: &'all Laid<'program>,
    locals: Vec<Type>,
}

/// Writes what an expression or a statement works out in a way the pass doesn't know.
struct Rest<'all, 'laid, 'program> {
    writes: &'all mut Writes<'laid, 'program>,
    inside: bool,
}

impl Change for Rest<'_, '_, '_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        if std::mem::replace(&mut self.inside, true) {
            self.writes.value(found, None);

            return true;
        }

        false
    }
}

impl Writes<'_, '_> {
    fn shape(&self, form: Option<usize>) -> Option<Shape> {
        self.laid.shape(form?)
    }

    fn held(&mut self, kind: Type) -> Local {
        self.locals.push(kind);

        Local(self.locals.len() - 1)
    }

    fn statements(&mut self, statements: &mut Vec<Statement>) {
        for mut statement in std::mem::take(statements) {
            self.statement(&mut statement, statements);
            statements.push(statement);
        }
    }

    /// Writes the statement, after those it adds to `before`.
    fn statement(&mut self, statement: &mut Statement, before: &mut Vec<Statement>) {
        match statement {
            Statement::Set(local, value) => self.value(value, Some(self.laid.local(*local))),
            Statement::Evaluate(value) => {
                let mut found = value;
                while let Expression::At(_, inner) = found {
                    found = inner;
                }
                if let Expression::SetElement(place, index, value) = found {
                    let form = self.laid.form_of(place);
                    self.place(place);
                    self.value(index, None);
                    self.element(form, value);
                } else {
                    self.value(found, None);
                }
            }
            Statement::Append(place, value) => {
                let form = self.laid.form_of(place);
                self.place(place);
                // What a function gives is a statement of its own, so that the pass after this sees it is only read.
                if let Some(shape) = self.shape(form)
                    && matches!(borrow::without_site(value), Expression::Call(..))
                    && matches!(place, Place::Local(_))
                {
                    let held = self.held(Type::Object);
                    self.value(value, None);
                    before.push(Statement::Set(held, std::mem::replace(value, read_of(held, shape))));
                } else {
                    self.element(form, value);
                }
            }
            Statement::Return(Some(value)) => self.value(value, Some(self.laid.returns[self.laid.at])),
            Statement::If { condition, then, otherwise } => {
                self.value(condition, None);
                self.statements(then);
                self.statements(otherwise);
            }
            Statement::Loop { condition, body, step, .. } => {
                self.value(condition, None);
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
            Statement::ForEach { body, .. } => self.statements(body),
            other => walk::statements(std::slice::from_mut(other), &mut Rest { writes: self, inside: true }),
        }
    }

    fn place(&mut self, place: &mut Place) {
        match place {
            Place::Local(_) => {}
            Place::Field(object, ..) => self.value(object, None),
            Place::Element(outer, index) => {
                self.place(outer);
                self.value(index, None);
            }
        }
    }

    /// Writes a value that a list of the form takes.
    fn element(&mut self, list: Option<usize>, value: &mut Expression) {
        match self.shape(list) {
            Some(shape) => self.numbers(value, shape),
            None => self.value(value, list.and_then(|list| self.laid.held_by(list))),
        }
    }

    /// Has the expression, which gives an object, give its numbers.
    fn numbers(&mut self, value: &mut Expression, shape: Shape) {
        let kinds = Type::Numbers(shape.kinds);
        if self.reads(value).is_some() {
            self.read(value);
            return;
        }
        match value {
            Expression::At(_, inner) => self.numbers(inner, shape),
            Expression::Conditional(condition, one, two) => {
                self.value(condition, None);
                self.numbers(one, shape);
                self.numbers(two, shape);
            }
            Expression::Throw(thrown, kind) => {
                self.value(thrown, None);
                *kind = kinds;
            }
            Expression::Leave(statement, kind) => {
                self.statement(statement, &mut Vec::new());
                *kind = kinds;
            }
            Expression::Initialize(object, class, values)
                if matches!(**object, Expression::Allocate(_))
                    && *class == shape.class
                    && values.len() == shape.kinds.count()
                    && values.iter().enumerate().all(|(at, (field, _))| at == *field) =>
            {
                let mut values: Vec<Expression> = std::mem::take(values).into_iter().map(|(_, value)| value).collect();
                for value in &mut values {
                    self.value(value, None);
                }
                *value = Expression::Numbers(shape.kinds, values);
            }
            Expression::Local(local) => *value = read_of(*local, shape),
            other => {
                self.value(other, None);
                let held = self.held(Type::Object);
                let made = std::mem::replace(other, Expression::Int(0));
                let sets = Expression::Assign(held, Box::new(made));
                *other = Expression::Then(Box::new(sets), Box::new(read_of(held, shape)));
            }
        }
    }

    /// How the list lays the element that the expression reads, or takes out of it.
    fn reads(&self, value: &Expression) -> Option<Shape> {
        match value {
            Expression::At(_, value) => self.reads(value),
            Expression::Index(list, _, kind) | Expression::Held(list, _, kind) if is_followed(*kind) => {
                self.shape(self.laid.form(list))
            }
            Expression::Mutate(symbol, place, ..)
                if symbol.strip_suffix(REFERENCES) == Some("sharp_list_remove_at") =>
            {
                self.shape(self.laid.form_of(place))
            }
            _ => None,
        }
    }

    /// Has the expression that [`Self::reads`] knows give the numbers of the element.
    fn read(&mut self, value: &mut Expression) {
        let Some(shape) = self.reads(value) else {
            return;
        };
        let numbers = Type::Numbers(shape.kinds);
        match value {
            Expression::At(_, value) => self.read(value),
            Expression::Index(list, index, kind) | Expression::Held(list, index, kind) => {
                let form = self.laid.form(list);
                self.value(list, form);
                self.value(index, None);
                *kind = numbers;
            }
            Expression::Mutate(symbol, place, given, returns) => {
                self.place(place);
                for given in given {
                    self.value(given, None);
                }
                *symbol = widened(symbol, shape.element).unwrap_or(symbol);
                *returns = Some(numbers);
            }
            _ => {}
        }
    }

    /// Writes the expression, whose value goes to a place of the form.
    fn value(&mut self, value: &mut Expression, goes: Option<usize>) {
        if let Some(shape) = self.reads(value) {
            self.read(value);
            let held = self.held(Type::Numbers(shape.kinds));
            let made = std::mem::replace(value, Expression::Int(0));
            *value = object_of(held, made, shape);
            return;
        }
        match value {
            Expression::At(_, value) | Expression::Called(_, value) | Expression::Gave(_, value) => {
                self.value(value, goes);
            }
            Expression::Assign(local, value) | Expression::Replace(local, value) => {
                self.value(value, Some(self.laid.local(*local)));
            }
            Expression::Then(first, second) => {
                self.value(first, None);
                self.value(second, goes);
            }
            Expression::Conditional(condition, one, two) => {
                self.value(condition, None);
                let goes = goes.or_else(|| self.laid.form(one)).or_else(|| self.laid.form(two));
                self.value(one, goes);
                self.value(two, goes);
            }
            Expression::Field(object, _, field) if self.reads(object).is_some() => {
                self.read(object);
                let numbers = std::mem::replace(object.as_mut(), Expression::Int(0));
                *value = Expression::Number(Box::new(numbers), *field);
            }
            Expression::SetField(object, class, field, value) => {
                self.value(object, None);
                self.value(value, self.laid.field(*class, *field));
            }
            Expression::Initialize(object, class, values) => {
                self.value(object, None);
                for (field, value) in values {
                    self.value(value, self.laid.field(*class, *field));
                }
            }
            Expression::Leave(statement, _) => {
                self.statement(statement, &mut Vec::new());
            }
            Expression::Call(function, given) => self.given(function.0, 0, given),
            Expression::New(_, function, given) => self.given(function.0, 1, given),
            Expression::Parallel(function, given, count) => {
                self.given(function.0, 0, given);
                self.value(count, None);
            }
            Expression::Invoke(slot, _, given) => match self.laid.runs.get(*slot).and_then(|runs| runs.first()) {
                Some(function) => self.given(*function, 0, given),
                None => given.iter_mut().for_each(|given| self.value(given, None)),
            },
            Expression::List(element, values) if *element == Element::Counted => {
                for value in values {
                    self.element(goes, value);
                }
                if let Some(shape) = self.shape(goes) {
                    *element = shape.element;
                }
            }
            Expression::Find(list, index, kind) if self.shape(self.laid.form(list)).is_some() => {
                let form = self.laid.form(list);
                self.value(list, form);
                self.value(index, None);
                if let Some(shape) = self.shape(form) {
                    let [list, index] = [list, index].map(|part| std::mem::replace(part.as_mut(), Expression::Int(0)));
                    *value = self.find(list, index, *kind, shape);
                }
            }
            Expression::Index(list, index, kind)
            | Expression::Held(list, index, kind)
            | Expression::Find(list, index, kind) => {
                let form = self.laid.form(list);
                self.value(list, form);
                self.value(index, None);
                if let Some(element) = form.and_then(|form| self.laid.held_by(form)) {
                    self.laid.retype(element, kind);
                }
            }
            Expression::Table { entries, .. } => {
                let element = goes.and_then(|goes| self.laid.held_by(goes));
                for (key, value) in entries {
                    self.value(key, None);
                    if let Some(value) = value {
                        self.value(value, element);
                    }
                }
            }
            Expression::Lookup(table, key, _, kind) => {
                let form = self.laid.form(table);
                self.value(table, form);
                self.value(key, None);
                if let Some(element) = form.and_then(|form| self.laid.held_by(form)) {
                    self.laid.retype(element, kind);
                }
            }
            Expression::EntryValue(table, _, kind) => {
                let form = self.laid.form(table);
                self.value(table, form);
                if let Some(element) = form.and_then(|form| self.laid.held_by(form)) {
                    self.laid.retype(element, kind);
                }
            }
            Expression::Put(place, key, value, _) => {
                let element = self.laid.form_of(place).and_then(|form| self.laid.held_by(form));
                self.place(place);
                self.value(key, None);
                if let Some(value) = value {
                    self.value(value, element);
                }
            }
            Expression::ListJoin(element, one, two) => {
                let goes = self.laid.form(one).or_else(|| self.laid.form(two)).or(goes);
                self.value(one, goes);
                self.value(two, goes);
                if let Some(shape) = self.shape(goes) {
                    *element = shape.element;
                }
            }
            Expression::Mutate(symbol, place, given, returns) => self.change(symbol, place, given, returns),
            Expression::Runtime(symbol, kind, given) => {
                let first = given.first().and_then(|given| self.laid.form(given));
                let is_own = gives_its_own(symbol);
                let form = if is_own { first.or(goes) } else { goes };
                for (at, given) in given.iter_mut().enumerate() {
                    self.value(given, if at == 0 && is_own { form } else { None });
                }
                let form = if *symbol == ADDRESSES { first } else { form };
                if (is_own || makes(symbol) || *symbol == ADDRESSES)
                    && let Some(shape) = self.shape(form)
                    && let Some(wide) = widened(symbol, shape.element)
                {
                    *symbol = wide;
                    if is_list(*kind) {
                        *kind = Type::List(shape.element);
                    }
                }
            }
            Expression::Around(before, value, after) => {
                self.statements(before);
                self.value(value, goes);
                self.statements(after);
            }
            other => walk::expression(other, &mut Rest { writes: self, inside: false }),
        }
    }

    /// The object of the element at the index, or null where the list has none there.
    fn find(&mut self, list: Expression, index: Expression, kind: Type, shape: Shape) -> Expression {
        let holds = [Type::List(shape.element), Type::Int, Type::Numbers(shape.kinds)].map(|kind| self.held(kind));
        let [held, at, numbers] = holds;
        let read = |local| Box::new(Expression::Local(local));
        let compare = |operator, right| Expression::Binary(operator, Type::Int, read(at), Box::new(right));
        let starts = compare(Binary::GreaterOrEqual, Expression::Int(0));
        let ends = compare(Binary::Less, Expression::Count(read(held)));
        let element = Expression::Index(read(held), read(at), Type::Numbers(shape.kinds));
        let found = Expression::Conditional(
            Box::new(Expression::And(Box::new(starts), Box::new(ends))),
            Box::new(object_of(numbers, element, shape)),
            Box::new(Expression::Null(kind)),
        );
        let found = Expression::Then(Box::new(Expression::Assign(at, Box::new(index))), Box::new(found));

        Expression::Then(Box::new(Expression::Assign(held, Box::new(list))), Box::new(found))
    }

    /// Writes the arguments of a call of the function, which go to its parameters from the first on.
    fn given(&mut self, function: usize, first: usize, given: &mut [Expression]) {
        for (at, given) in given.iter_mut().enumerate() {
            self.value(given, Some(self.laid.starts[function] + first + at));
        }
    }

    /// Writes a call of a function of sharp/runtime that changes the list at the place.
    fn change(
        &mut self,
        symbol: &mut &'static str,
        place: &mut Place,
        given: &mut [Expression],
        returns: &mut Option<Type>,
    ) {
        let form = match symbol.strip_suffix(REFERENCES) {
            Some("sharp_list_next_chunk" | "sharp_list_next_window") => {
                given.first().and_then(|given| self.laid.form(given))
            }
            _ => self.laid.form_of(place),
        };
        let groups = symbol.starts_with(GROUPS);
        let form = if groups { form.and_then(|form| self.laid.held_by(form)) } else { form };
        let inserts = groups || symbol.strip_suffix(REFERENCES) == Some("sharp_list_insert");
        self.place(place);
        for (at, given) in given.iter_mut().enumerate() {
            if inserts && at == 1 {
                self.element(form, given);
            } else {
                self.value(given, form);
            }
        }
        if let Some(shape) = self.shape(form)
            && let Some(wide) = widened(symbol, shape.element)
        {
            *symbol = wide;
            if let Some(kind) = returns
                && is_list(*kind)
            {
                *kind = Type::List(shape.element);
            }
        }
    }
}

/// The numbers of the object that the local holds.
fn read_of(local: Local, shape: Shape) -> Expression {
    let read = |field| Expression::Field(Box::new(Expression::Local(local)), shape.class, field);

    Expression::Numbers(shape.kinds, (0..shape.kinds.count()).map(read).collect())
}

/// A new object of the numbers that the expression gives, which the local holds until then.
fn object_of(held: Local, numbers: Expression, shape: Shape) -> Expression {
    let read = |at| Expression::Number(Box::new(Expression::Local(held)), at);
    let mut numbers = Some(Expression::Assign(held, Box::new(numbers)));
    let values = (0..shape.kinds.count()).map(|at| {
        let value = match numbers.take() {
            Some(sets) => Expression::Then(Box::new(sets), Box::new(read(at))),
            None => read(at),
        };

        (at, value)
    });
    let values = values.collect();

    Expression::Initialize(Box::new(Expression::Allocate(shape.class)), shape.class, values)
}
