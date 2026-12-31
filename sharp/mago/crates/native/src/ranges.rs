//! Which numbers each `int` of the program can be, so its code leaves out the checks that can't fail.
//!
//! An operator on `int`s throws where its result fits none, which takes a jump after each one. The whole program is
//! known here, so this works out the least and the greatest number that each local, field, parameter, result and
//! element can hold, as abstract interpretation does (Cousot and Cousot 1977). It walks every function with what the
//! conditions around a statement say of the locals, until no place grows any more. A place that keeps growing takes the
//! next number that the source writes, and then any at all. Two more walks take back what that gave away.

use mago_hash::HashMap;
use mago_hash::HashSet;

use crate::flat::is_known;
use crate::llvm::borrow::changed_by;
use crate::mir::Binary;
use crate::mir::CaseValue;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::range::Range;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each;
use crate::walk::each_in;
use crate::walk::parts;

/// The most elements of a list, and bytes of a text, as no process holds more.
const MOST: Range = Range { least: 0, most: 1 << 47 };

/// How often a place grows by itself, and then to a number of the source, before it can be any.
const GROWS: u8 = 3;
const STEPS: u8 = 14;

/// How many walks follow the ones that found every number, each of which only takes some away.
const TIGHTER: usize = 2;

/// What an operator on two `int`s needs no check for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sure {
    /// Its result is an `int`.
    pub(crate) fits: bool,
    /// Neither side is below 0.
    pub(crate) counts: bool,
    /// The right side is not 0.
    pub(crate) divides: bool,
    /// The left side is at most this.
    pub(crate) most: i64,
}

/// What is known of the `int`s of a program.
#[derive(Default)]
pub(crate) struct Ranges {
    /// Of each operator, by where the expression stands.
    sure: HashMap<*const Expression, Sure>,
    /// Of each parameter of each function, and of each field of each class.
    parameters: Vec<Vec<Range>>,
    fields: Vec<Vec<Range>>,
}

impl Ranges {
    /// Works the numbers out for a program that changes no more.
    pub(crate) fn of(program: &mut Program) -> Self {
        if !is_known(program) {
            return Self::default();
        }
        let mut functions = std::mem::take(&mut program.functions);
        let mut finder = Finder::new(program, &functions);
        while std::mem::take(&mut finder.changed) {
            finder.walk(&mut functions);
        }
        for _ in 0..TIGHTER {
            finder.walk_again(&mut functions);
        }
        finder.writes = true;
        finder.walk(&mut functions);
        let held = |cells: &Vec<Option<Cell>>| -> Vec<Range> {
            cells.iter().map(|cell| cell.map_or(Range::ALL, |cell| finder.read(cell))).collect()
        };

        let ranges = Self {
            parameters: finder.locals.iter().map(held).collect(),
            fields: finder.fields.iter().map(held).collect(),
            sure: std::mem::take(&mut finder.sure),
        };
        program.functions = functions;

        ranges
    }

    /// What is known of the operator's result, which is nothing for one that this never saw run.
    pub(crate) fn sure(&self, operator: &Expression) -> Sure {
        if std::env::var_os("NO_SURE").is_some() {
            return Sure::NOTHING;
        }
        self.sure.get(&std::ptr::from_ref(operator)).copied().unwrap_or(Sure::NOTHING)
    }

    pub(crate) fn parameter(&self, function: usize, index: usize) -> Range {
        if std::env::var_os("NO_PARAMS").is_some() {
            return Range::ALL;
        }
        self.parameters.get(function).and_then(|held| held.get(index)).copied().unwrap_or(Range::ALL)
    }

    pub(crate) fn field(&self, class: usize, index: usize) -> Range {
        if std::env::var_os("NO_FIELDS").is_some() {
            return Range::ALL;
        }
        self.fields.get(class).and_then(|held| held.get(index)).copied().unwrap_or(Range::ALL)
    }
}

impl Sure {
    pub(crate) const NOTHING: Self = Self { fits: false, counts: false, divides: false, most: i64::MAX };
}

/// A place that holds `int`s.
type Cell = usize;

/// A place that holds a `List`, a `Map` or a `Set`, which every place that a value moves to shares.
type Held = usize;

struct Known {
    /// The place that shares the numbers of this one, or this one.
    parent: Cell,
    now: Range,
    /// What the walk that takes numbers away found so far.
    next: Range,
    grown: u8,
}

/// What a collection holds.
#[derive(Clone, Copy)]
struct Collection {
    parent: Held,
    /// The `int`s among its elements or its values, and among its keys.
    elements: Cell,
    keys: Cell,
    /// The collections it holds.
    inner: Option<Held>,
    /// Code that is not known fills it.
    foreign: bool,
}

/// What an expression gives: its number, or the collection it is.
#[derive(Clone, Copy)]
struct Value {
    range: Range,
    held: Option<Held>,
}

/// What the code around a statement says of the locals. Of any other one, the place it is says it.
#[derive(Clone, Default)]
struct Around {
    locals: HashMap<usize, Range>,
    /// The code never gets here.
    is_over: bool,
}

struct Finder<'program> {
    program: &'program Program,
    known: Vec<Known>,
    collections: Vec<Collection>,
    locals: Vec<Vec<Option<Cell>>>,
    returns: Vec<Option<Cell>>,
    fields: Vec<Vec<Option<Cell>>>,
    held_locals: Vec<Vec<Option<Held>>>,
    held_returns: Vec<Option<Held>>,
    held_fields: Vec<Vec<Option<Held>>>,
    types: Vec<Vec<Type>>,
    results: Vec<Option<Type>>,
    /// Whether a call of the function gives what its body returns.
    plain: Vec<bool>,
    /// The collection that an expression makes, by where the expression stands.
    made: HashMap<*const Expression, Held>,
    /// The locals that a loop, or the body of a `try`, writes.
    written: HashMap<*const Statement, Vec<usize>>,
    /// The locals of the function that code which is not known writes.
    foreign: Vec<HashSet<usize>>,
    /// The numbers that the source writes, in order.
    numbers: Vec<i64>,
    around: Around,
    at: usize,
    changed: bool,
    /// Whether the walk takes numbers away.
    tightens: bool,
    /// Whether the walk says what is sure.
    writes: bool,
    sure: HashMap<*const Expression, Sure>,
}

impl<'program> Finder<'program> {
    fn new(program: &'program Program, functions: &[Function]) -> Self {
        let mut made = Self {
            program,
            known: Vec::new(),
            collections: Vec::new(),
            locals: Vec::new(),
            returns: Vec::new(),
            fields: Vec::new(),
            held_locals: Vec::new(),
            held_returns: Vec::new(),
            held_fields: Vec::new(),
            types: functions.iter().map(|function| function.locals.clone()).collect(),
            results: functions.iter().map(|function| function.returns).collect(),
            plain: functions.iter().map(|function| !function.asynchronous && function.yields.is_none()).collect(),
            made: HashMap::default(),
            written: HashMap::default(),
            foreign: functions.iter().map(foreign).collect(),
            numbers: numbers(functions),
            around: Around::default(),
            at: 0,
            changed: true,
            tightens: false,
            writes: false,
            sure: HashMap::default(),
        };
        for function in functions {
            let cells = function.locals.iter().map(|kind| made.cell_of(*kind)).collect();
            made.locals.push(cells);
            let held = function.locals.iter().map(|kind| made.held_of(*kind)).collect();
            made.held_locals.push(held);
            let cell = function.returns.and_then(|kind| made.cell_of(kind));
            made.returns.push(cell);
            let held = function.returns.and_then(|kind| made.held_of(kind));
            made.held_returns.push(held);
        }
        for class in &program.classes {
            let cells = class.fields.iter().map(|kind| made.cell_of(*kind)).collect();
            made.fields.push(cells);
            let held = class.fields.iter().map(|kind| made.held_of(*kind)).collect();
            made.held_fields.push(held);
        }
        made.share_fields();
        made.fill();

        made
    }

    /// Has the fields that code reads through another class be one place: those a class takes from one above it, and
    /// the number that says which case of an enum an object is.
    fn share_fields(&mut self) {
        let classes = &self.program.classes;
        let by_name: HashMap<&[u8], usize> =
            classes.iter().enumerate().map(|(index, class)| (class.name.as_slice(), index)).collect();
        let mut first_case: HashMap<usize, usize> = HashMap::default();
        for (index, class) in classes.iter().enumerate() {
            for above in class.above.iter().filter_map(|name| by_name.get(name.as_slice())) {
                for field in 0..class.fields.len().min(classes[*above].fields.len()) {
                    if let (Some(one), Some(other)) = (self.fields[index][field], self.fields[*above][field]) {
                        self.share(one, other);
                    }
                    if let (Some(one), Some(other)) = (self.held_fields[index][field], self.held_fields[*above][field])
                    {
                        self.join(one, other);
                    }
                }
            }
            if let Some(of) = class.case_of {
                let first = *first_case.entry(of).or_insert(index);
                if let (Some(Some(one)), Some(Some(other))) = (self.fields[index].first(), self.fields[first].first()) {
                    self.share(*one, *other);
                }
            }
        }
    }

    /// Puts what is in a place before any code of the program runs there.
    fn fill(&mut self) {
        for (index, class) in self.program.classes.iter().enumerate() {
            for field in 0..class.fields.len() {
                let Some(cell) = self.fields[index][field] else {
                    continue;
                };
                // A new object holds zeros, and the runtime fills an exception's.
                self.put(cell, if class.exception.is_some() { Range::ALL } else { Range::of(0) });
                for case in &class.cases {
                    if let Some(CaseValue::Int(value)) = case.get(field) {
                        self.put(cell, Range::of(*value));
                    }
                }
            }
        }
        let worker = self.program.worker.as_ref().map(|worker| [worker.start.0, worker.stop.0]);
        for function in std::iter::once(self.program.main.0).chain(worker.into_iter().flatten()) {
            self.called_from_outside(function);
        }
        for function in 0..self.foreign.len() {
            for local in self.foreign[function].clone() {
                self.any(function, local);
            }
        }
    }

    fn called_from_outside(&mut self, function: usize) {
        for local in 0..self.types[function].len() {
            self.any(function, local);
        }
    }

    /// The local holds anything of its type.
    fn any(&mut self, function: usize, local: usize) {
        if let Some(cell) = self.locals[function][local] {
            self.put(cell, Range::ALL);
        }
        if let Some(held) = self.held_locals[function][local] {
            self.fill_with_any(held);
        }
    }

    fn cell(&mut self) -> Cell {
        self.known.push(Known { parent: self.known.len(), now: Range::NONE, next: Range::NONE, grown: 0 });

        self.known.len() - 1
    }

    fn cell_of(&mut self, kind: Type) -> Option<Cell> {
        matches!(kind, Type::Int | Type::MaybeInt).then(|| self.cell())
    }

    fn collection(&mut self) -> Held {
        let (elements, keys) = (self.cell(), self.cell());
        let parent = self.collections.len();
        self.collections.push(Collection { parent, elements, keys, inner: None, foreign: false });

        parent
    }

    fn held_of(&mut self, kind: Type) -> Option<Held> {
        is_collection(kind).then(|| self.collection())
    }

    fn cell_root(&self, mut cell: Cell) -> Cell {
        while self.known[cell].parent != cell {
            cell = self.known[cell].parent;
        }

        cell
    }

    fn root(&self, mut held: Held) -> Held {
        while self.collections[held].parent != held {
            held = self.collections[held].parent;
        }

        held
    }

    fn read(&self, cell: Cell) -> Range {
        self.known[self.cell_root(cell)].now
    }

    /// The numbers can be in the place.
    fn put(&mut self, cell: Cell, range: Range) {
        let cell = self.cell_root(cell);
        let known = &mut self.known[cell];
        if self.tightens {
            known.next = known.next.or(range);
            return;
        }
        let more = known.now.or(range);
        if more == known.now || self.writes {
            return;
        }
        known.grown = known.grown.saturating_add(1);
        let was = known.now;
        known.now = match known.grown {
            0..=GROWS => more,
            grown if grown <= STEPS => more.up_to(was, &self.numbers),
            _ => more.up_to(was, &[]),
        };
        self.changed = true;
    }

    /// Has two places be one.
    fn share(&mut self, one: Cell, other: Cell) {
        let (one, other) = (self.cell_root(one), self.cell_root(other));
        if one == other {
            return;
        }
        self.known[other].parent = one;
        let (now, next) = (self.known[other].now, self.known[other].next);
        self.known[one].now = self.known[one].now.or(now);
        self.known[one].next = self.known[one].next.or(next);
        self.changed = true;
    }

    /// Has the two places hold one collection, as a value moves between them.
    fn join(&mut self, one: Held, other: Held) {
        let mut pending = vec![(one, other)];
        while let Some((one, other)) = pending.pop() {
            let (one, other) = (self.root(one), self.root(other));
            if one == other {
                continue;
            }
            self.changed = true;
            let taken = self.collections[other];
            self.collections[other].parent = one;
            let kept = self.collections[one];
            self.share(kept.elements, taken.elements);
            self.share(kept.keys, taken.keys);
            match (kept.inner, taken.inner) {
                (Some(one), Some(other)) => pending.push((one, other)),
                (None, inner) => self.collections[one].inner = inner,
                _ => {}
            }
            if kept.foreign != taken.foreign {
                self.collections[one].foreign = false;
                self.fill_with_any(one);
            }
        }
    }

    /// Code that is not known fills the collection, and what it holds.
    fn fill_with_any(&mut self, held: Held) {
        let mut next = Some(held);
        while let Some(held) = next {
            let held = self.root(held);
            if std::mem::replace(&mut self.collections[held].foreign, true) {
                return;
            }
            let Collection { elements, keys, inner, .. } = self.collections[held];
            self.put(elements, Range::ALL);
            self.put(keys, Range::ALL);
            next = inner;
        }
    }

    /// The collections that the collection holds.
    fn inner(&mut self, held: Held) -> Held {
        let held = self.root(held);
        if let Some(inner) = self.collections[held].inner {
            return self.root(inner);
        }
        let inner = self.collection();
        self.collections[held].inner = Some(inner);
        if self.collections[held].foreign {
            self.fill_with_any(inner);
        }

        inner
    }

    /// The collection that the expression makes.
    fn made(&mut self, expression: *const Expression) -> Held {
        if let Some(made) = self.made.get(&expression) {
            return *made;
        }
        let made = self.collection();
        self.made.insert(expression, made);

        made
    }

    /// A collection of what code that is not known gives.
    fn unknown(&mut self, expression: *const Expression) -> Value {
        let held = self.made(expression);
        self.fill_with_any(held);

        Value { range: Range::ALL, held: Some(held) }
    }

    /// The value goes to the place of a collection.
    fn moves(&mut self, value: Value, to: Option<Held>) {
        match (value.held, to) {
            (Some(from), Some(to)) => self.join(to, from),
            (None, Some(to)) => self.fill_with_any(to),
            _ => {}
        }
    }

    /// The value becomes an element of the collection.
    fn adds(&mut self, value: Value, to: Option<Held>) {
        let Some(to) = to else {
            return;
        };
        let elements = self.collections[self.root(to)].elements;
        self.put(elements, value.range);
        if let Some(from) = value.held {
            let inner = self.inner(to);
            self.join(inner, from);
        }
    }

    /// The value becomes a key of the collection.
    fn keys(&mut self, key: Value, of: Option<Held>) {
        if let Some(of) = of {
            let keys = self.collections[self.root(of)].keys;
            self.put(keys, key.range);
        }
    }

    /// An element of the type that the collection has.
    fn element(&mut self, of: Option<Held>, kind: Type) -> Value {
        let Some(of) = of else {
            return Value::ANY;
        };
        let range = self.read(self.collections[self.root(of)].elements);

        Value { range, held: is_collection(kind).then(|| self.inner(of)) }
    }

    /// Walks every function once.
    fn walk(&mut self, functions: &mut [Function]) {
        for (index, function) in functions.iter_mut().enumerate() {
            self.at = index;
            self.around = Around::default();
            self.statements(&mut function.body);
        }
    }

    /// Finds the numbers of each place anew, from what each of them holds now.
    fn walk_again(&mut self, functions: &mut [Function]) {
        for known in &mut self.known {
            known.next = Range::NONE;
        }
        self.tightens = true;
        for collection in 0..self.collections.len() {
            if self.root(collection) == collection && self.collections[collection].foreign {
                let Collection { elements, keys, .. } = self.collections[collection];
                self.put(elements, Range::ALL);
                self.put(keys, Range::ALL);
            }
        }
        self.fill();
        self.walk(functions);
        self.tightens = false;
        for known in &mut self.known {
            known.now = known.next;
        }
    }

    fn local(&self, local: Local) -> Range {
        match (self.around.locals.get(&local.0), self.locals[self.at][local.0]) {
            (Some(range), Some(_)) => *range,
            (_, Some(cell)) => self.read(cell),
            _ => Range::ALL,
        }
    }

    /// The local is given the value.
    fn set(&mut self, local: Local, value: Value) {
        if let Some(cell) = self.locals[self.at][local.0] {
            self.put(cell, value.range);
            if !self.foreign[self.at].contains(&local.0) {
                self.around.locals.insert(local.0, value.range);
            }
        }
        self.moves(value, self.held_locals[self.at][local.0]);
    }

    /// Nothing around the code says what the locals hold any more.
    fn forget(&mut self, locals: &[usize]) {
        for local in locals {
            self.around.locals.remove(local);
        }
    }

    fn written(&mut self, statement: &Statement) -> Vec<usize> {
        let place = std::ptr::from_ref(statement);
        if let Some(written) = self.written.get(&place) {
            return written.clone();
        }
        let mut written = Vec::new();
        each_in(std::slice::from_ref(statement), &mut |node| {
            changed_by(node, &mut |local| {
                if !written.contains(&local.0) {
                    written.push(local.0);
                }
            });
        });
        self.written.insert(place, written.clone());

        written
    }

    fn statements(&mut self, statements: &mut [Statement]) {
        for statement in statements {
            self.statement(statement);
        }
    }

    fn statement(&mut self, statement: &mut Statement) {
        match statement {
            Statement::Set(local, value) => {
                let value = self.value(value);
                self.set(*local, value);
            }
            Statement::Return(value) => {
                if let Some(value) = value {
                    let value = self.value(value);
                    if let Some(cell) = self.returns[self.at] {
                        self.put(cell, value.range);
                    }
                    self.moves(value, self.held_returns[self.at]);
                }
                self.around.is_over = true;
            }
            Statement::Throw(value) => {
                self.value(value);
                self.around.is_over = true;
            }
            Statement::Break(_) | Statement::Continue(_) | Statement::Goto(_) => self.around.is_over = true,
            Statement::Label(_) => self.around = Around::default(),
            Statement::Append(place, value) => {
                let list = self.place(place);
                let value = self.value(value);
                self.adds(value, list);
            }
            Statement::Clear(place, _) => {
                self.place(place);
            }
            Statement::If { condition, then, otherwise } => {
                self.value(condition);
                let before = self.around.clone();
                self.where_is(condition, true);
                self.statements(then);
                let after = std::mem::replace(&mut self.around, before);
                self.where_is(condition, false);
                self.statements(otherwise);
                self.around.or(&after);
            }
            Statement::Loop { .. } => self.turns(statement),
            Statement::Try { .. } => {
                let written = self.written(statement);
                let Statement::Try { body, catches, finally } = statement else {
                    return;
                };
                let mut before = self.around.clone();
                before.locals.retain(|local, _| !written.contains(local));
                self.statements(body);
                for catch in catches {
                    self.around = before.clone();
                    self.statements(&mut catch.body);
                }
                self.around = before.clone();
                self.statements(finally);
                self.around = before;
            }
            Statement::ForEach { .. } => {
                let written = self.written(statement);
                self.forget(&written);
                if let Statement::ForEach { body, .. } = statement {
                    self.statements(body);
                }
                self.forget(&written);
                self.around.is_over = false;
            }
            _ => parts(statement, &mut |child| self.child(child)),
        }
    }

    /// Walks a loop once, where any turn before may have written what it writes.
    fn turns(&mut self, statement: &mut Statement) {
        let written = self.written(statement);
        let Statement::Loop { condition, body, step, test_first } = statement else {
            return;
        };
        self.forget(&written);
        let start = self.around.clone();
        self.value(condition);
        let tested = self.around.clone();
        if *test_first {
            self.where_is(condition, true);
        } else {
            self.around = start;
        }
        let entered = self.around.clone();
        self.statements(body);
        let (breaks, continues) = leaves(body);
        if continues || self.around.is_over {
            self.around = entered;
            self.forget(&written);
        }
        self.statements(step);
        self.around = tested;
        self.forget(&written);
        if !breaks {
            self.where_is(condition, false);
        }
        self.around.is_over = false;
    }

    /// What the place holds, where that is a collection.
    fn place(&mut self, place: &mut Place) -> Option<Held> {
        match place {
            Place::Local(local) => self.held_locals[self.at][local.0],
            Place::Field(object, class, field) => {
                self.value(object);

                self.held_fields[class.0][*field]
            }
            Place::Element(outer, index) => {
                let outer = self.place(outer);
                self.value(index);

                outer.map(|outer| self.inner(outer))
            }
        }
    }

    /// Walks what stands in code that this does not know.
    fn child(&mut self, child: Child<'_>) {
        match child {
            Child::Expression(expression) => {
                self.value(expression);
            }
            Child::Place(place) => {
                if let Some(held) = self.place(place) {
                    self.fill_with_any(held);
                }
            }
            Child::Statement(statement) => self.statement(statement),
            Child::Statements(statements) => self.statements(statements),
        }
    }

    fn arguments(&mut self, called: usize, first: usize, arguments: &mut [Expression]) {
        for (index, argument) in arguments.iter_mut().enumerate() {
            let value = self.value(argument);
            self.gives(called, first + index, value);
        }
    }

    /// A call gives the function the value for the parameter.
    fn gives(&mut self, called: usize, parameter: usize, value: Value) {
        if let Some(cell) = self.locals[called].get(parameter).copied().flatten() {
            self.put(cell, value.range);
        }
        self.moves(value, self.held_locals[called].get(parameter).copied().flatten());
    }

    /// What a call of the function gives.
    fn given(&mut self, called: usize, expression: *const Expression) -> Value {
        if !self.plain[called] {
            // Whoever reads what it gives at last is not followed.
            return self.unknown(expression);
        }
        let range = self.returns[called].map_or(Range::ALL, |cell| self.read(cell));

        Value { range, held: self.held_returns[called] }
    }

    /// Walks the expression, and says what it gives.
    fn value(&mut self, expression: &mut Expression) -> Value {
        let place = std::ptr::from_ref(expression);
        let is_and = matches!(expression, Expression::And(..));
        match expression {
            Expression::Int(value) => Value::of(Range::of(*value)),
            Expression::Local(local) => Value { range: self.local(*local), held: self.held_locals[self.at][local.0] },
            Expression::Assign(local, value) => {
                let value = self.value(value);
                self.set(*local, value);

                Value { range: value.range, held: self.held_locals[self.at][local.0] }
            }
            Expression::Replace(local, value) => {
                let before = Value { range: self.local(*local), held: self.held_locals[self.at][local.0] };
                let value = self.value(value);
                self.set(*local, value);

                before
            }
            Expression::Then(first, second) => {
                self.value(first);

                self.value(second)
            }
            Expression::At(_, value) | Expression::Some(value) | Expression::Unwrap(value) => self.value(value),
            Expression::Around(before, value, after) => {
                self.statements(before);
                let value = self.value(value);
                self.statements(after);

                value
            }
            Expression::Conditional(condition, then, otherwise) => {
                self.value(condition);
                let before = self.around.clone();
                self.where_is(condition, true);
                let then = self.value(then);
                let after = std::mem::replace(&mut self.around, before);
                self.where_is(condition, false);
                let otherwise = self.value(otherwise);
                self.around.or(&after);
                if let (Some(one), Some(other)) = (then.held, otherwise.held) {
                    self.join(one, other);
                } else if let Some(held) = then.held.or(otherwise.held) {
                    self.fill_with_any(held);
                }

                Value { range: then.range.or(otherwise.range), held: then.held.or(otherwise.held) }
            }
            Expression::And(one, other) | Expression::Or(one, other) => {
                self.value(one);
                let after = self.around.clone();
                self.where_is(one, is_and);
                self.value(other);
                self.around.or(&after);

                Value::ANY
            }
            Expression::Binary(operator, Type::Int, one, other) => {
                let operator = *operator;
                let one = self.value(one).range;
                let other = self.value(other).range;

                Value::of(self.operates(place, operator, one, other))
            }
            Expression::Unary(Unary::NegateInt, value) => {
                let value = self.value(value).range;

                Value::of(self.operates(place, Binary::Subtract, Range::of(0), value))
            }
            Expression::Unary(Unary::BitwiseNot, value) => {
                let value = self.value(value).range;

                Value::of(Range::of(-1).minus(value).0)
            }
            Expression::Call(called, arguments) => {
                let called = called.0;
                self.arguments(called, 0, arguments);

                self.given(called, place)
            }
            Expression::New(_, constructor, arguments) | Expression::Value(_, constructor, arguments) => {
                self.arguments(constructor.0, 1, arguments);

                Value::ANY
            }
            Expression::Invoke(slot, _, arguments) => {
                let values: Vec<Value> = arguments.iter_mut().map(|argument| self.value(argument)).collect();
                let given = self.made(place);
                let mut range = Range::NONE;
                let classes = self.program.classes.iter();
                let called: HashSet<usize> =
                    classes.filter_map(|class| class.methods.get(*slot).copied().flatten()).map(|it| it.0).collect();
                for called in called {
                    for (index, value) in values.iter().enumerate() {
                        self.gives(called, index, *value);
                    }
                    let value = self.given(called, place);
                    range = range.or(value.range);
                    self.moves(value, Some(given));
                }

                Value { range, held: Some(given) }
            }
            Expression::Field(object, class, field) => {
                self.value(object);
                let range = self.fields[class.0][*field].map_or(Range::ALL, |cell| self.read(cell));

                Value { range, held: self.held_fields[class.0][*field] }
            }
            Expression::SetField(object, class, field, value) => {
                self.value(object);
                let value = self.value(value);
                self.writes_field(class.0, *field, value);

                value
            }
            Expression::Initialize(object, class, values) => {
                self.value(object);
                for (field, value) in values {
                    let value = self.value(value);
                    self.writes_field(class.0, *field, value);
                }

                Value::ANY
            }
            Expression::Fields(flat, from, values) => {
                if let Some(from) = from {
                    self.value(from);
                }
                for (field, value) in values {
                    let value = self.value(value);
                    // The last field of one that can be null has no place in the class.
                    if *field < self.fields[flat.class].len() {
                        self.writes_field(flat.class, *field, value);
                    }
                }

                Value::ANY
            }
            Expression::Part(value, field) => {
                let kind = self.kind(value);
                self.value(value);
                let Some(Type::Struct(flat)) = kind else {
                    return self.unknown(place);
                };
                let cell = self.fields[flat.class].get(*field).copied().flatten();
                let held = self.held_fields[flat.class].get(*field).copied().flatten();

                Value { range: cell.map_or(Range::ALL, |cell| self.read(cell)), held }
            }
            Expression::List(_, values) => {
                let list = Some(self.made(place));
                for value in values {
                    let value = self.value(value);
                    self.adds(value, list);
                }

                Value { range: Range::ALL, held: list }
            }
            Expression::Index(list, index, kind) | Expression::Find(list, index, kind) => {
                let list = self.value(list).held;
                self.value(index);

                self.element(list, *kind)
            }
            Expression::SetElement(list, index, value) => {
                let list = self.place(list);
                self.value(index);
                let value = self.value(value);
                self.adds(value, list);

                value
            }
            Expression::ListJoin(_, one, other) => {
                let (one, other) = (self.value(one), self.value(other));
                self.moves(other, one.held);

                one
            }
            Expression::Count(value)
            | Expression::Size(value)
            | Expression::Places(value)
            | Expression::TextLength(value) => {
                self.value(value);

                Value::of(MOST)
            }
            Expression::Table { entries, .. } => {
                let table = Some(self.made(place));
                for (key, value) in entries {
                    let key = self.value(key);
                    self.keys(key, table);
                    if let Some(value) = value {
                        let value = self.value(value);
                        self.adds(value, table);
                    }
                }

                Value { range: Range::ALL, held: table }
            }
            Expression::Lookup(table, key, _, kind) => {
                let table = self.value(table).held;
                self.value(key);

                self.element(table, *kind)
            }
            Expression::Has(table, key, _) => {
                self.value(table);
                self.value(key);

                Value::ANY
            }
            Expression::Put(table, key, value, _) => {
                let table = self.place(table);
                let key = self.value(key);
                self.keys(key, table);
                let Some(value) = value else {
                    return Value::ANY;
                };
                let value = self.value(value);
                self.adds(value, table);

                value
            }
            Expression::Remove(table, key, _) => {
                self.place(table);
                self.value(key);

                Value::ANY
            }
            Expression::Take(from, key, _, kind) => {
                let from = self.place(from);
                self.value(key);

                self.element(from, *kind)
            }
            Expression::EntryKey(table, at, ..) => {
                let table = self.value(table).held;
                self.value(at);

                Value::of(table.map_or(Range::ALL, |table| self.read(self.collections[self.root(table)].keys)))
            }
            Expression::EntryValue(table, at, kind, _) => {
                let table = self.value(table).held;
                self.value(at);

                self.element(table, *kind)
            }
            Expression::Keys(table, ..) => {
                let table = self.value(table).held;
                let list = Some(self.made(place));
                let range = table.map_or(Range::ALL, |table| self.read(self.collections[self.root(table)].keys));
                self.adds(Value::of(range), list);

                Value { range: Range::ALL, held: list }
            }
            Expression::Values(table, kind, _) => {
                let table = self.value(table).held;
                let list = Some(self.made(place));
                let value = self.element(table, *kind);
                self.adds(value, list);

                Value { range: Range::ALL, held: list }
            }
            Expression::Null(kind) => {
                let held = is_collection(*kind).then(|| self.made(place));

                Value { range: Range::NONE, held }
            }
            Expression::Throw(exception, _) => {
                self.value(exception);
                self.around.is_over = true;

                Value { range: Range::NONE, held: Some(self.made(place)) }
            }
            Expression::Leave(statement, _) => {
                self.statement(statement);
                self.around.is_over = true;

                Value { range: Range::NONE, held: Some(self.made(place)) }
            }
            Expression::Runtime(symbol, _, arguments) | Expression::Given(symbol, _, arguments) => {
                let symbol = *symbol;
                self.gives_functions(arguments);
                let values: Vec<Value> = arguments.iter_mut().map(|argument| self.value(argument)).collect();

                self.runtime(symbol, &values).unwrap_or_else(|| self.unknown(place))
            }
            Expression::Mutate(symbol, list, arguments, _) => {
                let symbol = *symbol;
                self.gives_functions(arguments);
                let list = self.place(list);
                let values: Vec<Value> = arguments.iter_mut().map(|argument| self.value(argument)).collect();

                self.mutates(symbol, list, &values, place)
            }
            Expression::Sorted(order, kind, list, by) => {
                let list = self.value(list);
                let by = self.value(by);
                self.gives(order.0, 0, by);
                let element = self.element(list.held, *kind);
                self.gives(order.0, 1, element);
                self.gives(order.0, 2, element);

                list
            }
            Expression::Parallel(called, arguments, count) => {
                self.called_from_outside(called.0);
                for argument in arguments {
                    self.value(argument);
                }
                self.value(count);

                self.unknown(place)
            }
            _ => {
                children(expression, &mut |child| self.child(child));

                self.unknown(place)
            }
        }
    }

    fn writes_field(&mut self, class: usize, field: usize, value: Value) {
        if let Some(cell) = self.fields[class][field] {
            self.put(cell, value.range);
        }
        self.moves(value, self.held_fields[class][field]);
    }

    /// The runtime calls the function values among the arguments with anything.
    fn gives_functions(&mut self, arguments: &[Expression]) {
        let is_other = |kind: Option<Type>| kind.is_none_or(|kind| matches!(kind, Type::Function(_)));
        if !arguments.iter().any(|argument| is_other(self.kind(argument))) {
            return;
        }
        let methods: HashSet<usize> =
            self.program.classes.iter().flat_map(|class| class.methods.iter().flatten()).map(|it| it.0).collect();
        for method in methods {
            self.called_from_outside(method);
        }
    }

    /// The type of the expression, where that is easy to say.
    fn kind(&self, expression: &Expression) -> Option<Type> {
        Some(match expression {
            Expression::Local(local) | Expression::Assign(local, _) | Expression::Replace(local, _) => {
                self.types[self.at][local.0]
            }
            Expression::At(_, value) | Expression::Then(_, value) | Expression::Around(_, value, _) => {
                self.kind(value)?
            }
            Expression::Conditional(_, one, other) => self.kind(one).or_else(|| self.kind(other))?,
            Expression::Call(called, _) if self.plain[called.0] => self.results[called.0]?,
            Expression::Call(..) => Type::Async,
            Expression::Invoke(_, Some(kind), _)
            | Expression::Index(_, _, kind)
            | Expression::Find(_, _, kind)
            | Expression::Lookup(_, _, _, kind)
            | Expression::Take(_, _, _, kind)
            | Expression::EntryKey(_, _, kind, _)
            | Expression::EntryValue(_, _, kind, _)
            | Expression::Runtime(_, kind, _)
            | Expression::Given(_, kind, _)
            | Expression::Throw(_, kind)
            | Expression::Leave(_, kind)
            | Expression::Null(kind)
            | Expression::Unboxed(kind, _)
            | Expression::Mutate(_, _, _, Some(kind)) => *kind,
            Expression::Field(_, class, field) | Expression::SetField(_, class, field, _) => {
                self.program.classes[class.0].fields[*field]
            }
            Expression::Part(value, field) => match self.kind(value)? {
                Type::Struct(flat) => flat.fields[*field],
                _ => return None,
            },
            Expression::Value(flat, ..) | Expression::Fields(flat, ..) => Type::Struct(*flat),
            Expression::SetElement(_, _, value) | Expression::Put(_, _, Some(value), _) => self.kind(value)?,
            Expression::Int(_)
            | Expression::Count(_)
            | Expression::Size(_)
            | Expression::Places(_)
            | Expression::TextLength(_)
            | Expression::FloatToInt(_) => Type::Int,
            Expression::Float(_) | Expression::IntToFloat(_) => Type::Float,
            Expression::Bool(_) | Expression::And(..) | Expression::Or(..) | Expression::IsNull(_) => Type::Bool,
            Expression::Binary(operator, kind, ..) if opposite(*operator).is_none() => *kind,
            Expression::Binary(..) => Type::Bool,
            Expression::Text(_) | Expression::Join(_) | Expression::IntToText(_) => Type::Text,
            Expression::List(element, _) | Expression::ListJoin(element, ..) => Type::List(*element),
            Expression::Keys(..) | Expression::Values(..) | Expression::Sorted(..) => Type::List(Element::Counted),
            Expression::New(..)
            | Expression::Allocate(_)
            | Expression::Initialize(..)
            | Expression::Case(..)
            | Expression::Statics(_)
            | Expression::Facts => Type::Object,
            Expression::Table { values, .. } => Type::Table { text: false, values: *values },
            _ => return None,
        })
    }

    /// What the runtime's function gives, where that is known.
    fn runtime(&mut self, symbol: &str, values: &[Value]) -> Option<Value> {
        let range = |index: usize| values.get(index).map_or(Range::ALL, |value| value.range);
        let list = values.first().and_then(|value| value.held);
        Some(match symbol {
            "sharp_abs_int" => Value::of(range(0).or(Range::of(0).minus(range(0)).0).and(Range::from(0))),
            "sharp_greater_int" => Value::of(range(0).most(range(1))),
            "sharp_lesser_int" => Value::of(range(0).least(range(1))),
            "sharp_max" | "sharp_min" => self.element(list, Type::Int),
            "sharp_strlen" | "sharp_mb_strlen" | "sharp_text_letters_count" | "sharp_text_until" => Value::of(MOST),
            "sharp_text_character_end" | "sharp_text_line_end" => Value::of(MOST),
            "sharp_text_after" | "sharp_text_line_after" | "sharp_text_kinds" => Value::of(Range { least: -1, ..MOST }),
            "sharp_text_character_at" | "sharp_text_character_of" => {
                Value::of(Range { least: 0, most: i64::from(u32::MAX) })
            }
            "sharp_number_compare" | "sharp_bccomp" => Value::of(Range { least: -1, most: 1 }),
            _ if ["sharp_list_reversed_", "sharp_list_slice_", "sharp_list_sorted_"]
                .iter()
                .any(|start| symbol.starts_with(start)) =>
            {
                Value { range: Range::ALL, held: list }
            }
            _ => return None,
        })
    }

    /// Follows the runtime's function that changes the list, and says what it gives.
    fn mutates(&mut self, symbol: &str, list: Option<Held>, values: &[Value], place: *const Expression) -> Value {
        let is = |start: &str| symbol.starts_with(start);
        if is("sharp_list_remove_at_") || is("sharp_list_take_out_") || is("sharp_list_clear_") {
            let held = list.map(|list| self.inner(list));

            return Value { range: self.element(list, Type::Int).range, held };
        }
        if is("sharp_list_insert_") || is("sharp_list_set_") {
            for value in values {
                // The index is taken for an element too, which only gives the list more numbers than it has.
                self.adds(*value, list);
            }

            return self.unknown(place);
        }
        if is("sharp_list_extend_") {
            for value in values {
                self.moves(*value, list);
            }

            return self.unknown(place);
        }
        if let Some(list) = list {
            self.fill_with_any(list);
        }

        self.unknown(place)
    }

    /// The numbers the operator gives of the two, and what is sure of it.
    fn operates(&mut self, place: *const Expression, operator: Binary, one: Range, other: Range) -> Range {
        let (range, fits) = one.operate(operator, other);
        if self.writes {
            let is_none = one.is_none() || other.is_none();
            let sure = Sure {
                fits: fits && !is_none,
                counts: one.least >= 0 && other.least >= 0 && !is_none,
                divides: !other.has(0) && !is_none,
                most: if is_none { i64::MAX } else { one.most },
            };
            self.sure
                .entry(place)
                .and_modify(|held| {
                    held.fits &= sure.fits;
                    held.counts &= sure.counts;
                    held.divides &= sure.divides;
                    held.most = held.most.max(sure.most);
                })
                .or_insert(sure);
        }

        range
    }

    /// Takes away what the locals can't be where the condition is so, or is not.
    fn where_is(&mut self, condition: &Expression, holds: bool) {
        match condition {
            Expression::At(_, condition) | Expression::Then(_, condition) => self.where_is(condition, holds),
            Expression::Unary(Unary::Not, condition) => self.where_is(condition, !holds),
            Expression::And(one, other) if holds => {
                self.first_is(one, other, true);
                self.where_is(other, true);
            }
            Expression::Or(one, other) if !holds => {
                self.first_is(one, other, false);
                self.where_is(other, false);
            }
            Expression::And(one, other) | Expression::Or(one, other) => {
                // The first side says so alone, or the second does once the first did not.
                let mut second = self.around.clone();
                self.first_is(one, other, holds);
                std::mem::swap(&mut self.around, &mut second);
                self.first_is(one, other, !holds);
                self.where_is(other, holds);
                self.around.or(&second);
            }
            Expression::Binary(operator @ (Binary::Equal | Binary::NotEqual), Type::Bool, one, other) => {
                let is_same = holds == (*operator == Binary::Equal);
                if let Some(is) = self.decided(other) {
                    self.first_is(one, other, is == is_same);
                } else if let Some(is) = self.decided(one) {
                    self.where_is(other, is == is_same);
                }
            }
            Expression::Binary(operator, Type::Int, one, other) if changed_in(other).is_empty() => {
                let Some(operator) = (if holds { Some(*operator) } else { opposite(*operator) }) else {
                    return;
                };
                let (first, second) = (self.glance(one), self.glance(other));
                self.narrow(one, first.compared(operator, second));
                if let Some(turned) = turned(operator) {
                    self.narrow(other, second.compared(turned, first));
                }
            }
            _ => {}
        }
    }

    /// [`Self::where_is`] of a condition that `other` ran after.
    fn first_is(&mut self, condition: &Expression, other: &Expression, holds: bool) {
        let kept: Vec<(usize, Option<Range>)> =
            changed_in(other).into_iter().map(|local| (local, self.around.locals.get(&local).copied())).collect();
        self.where_is(condition, holds);
        for (local, range) in kept {
            match range {
                Some(range) => _ = self.around.locals.insert(local, range),
                None => _ = self.around.locals.remove(&local),
            }
        }
    }

    /// Whether the condition holds, where the numbers it compares say so.
    fn decided(&self, condition: &Expression) -> Option<bool> {
        match condition {
            Expression::Bool(holds) => Some(*holds),
            Expression::At(_, condition) => self.decided(condition),
            Expression::Unary(Unary::Not, condition) => self.decided(condition).map(|holds| !holds),
            Expression::Binary(operator, Type::Int, one, other) => {
                let (one, other) = (self.glance(one), self.glance(other));
                if one.is_none() || other.is_none() {
                    None
                } else if one.compared(*operator, other).is_none() {
                    Some(false)
                } else {
                    one.compared(opposite(*operator)?, other).is_none().then_some(true)
                }
            }
            _ => None,
        }
    }

    /// The expression is one of the numbers, where it is a local.
    fn narrow(&mut self, expression: &Expression, range: Range) {
        match expression {
            Expression::At(_, value) | Expression::Unwrap(value) => self.narrow(value, range),
            Expression::Local(local) | Expression::Assign(local, _)
                if self.locals[self.at][local.0].is_some() && !self.foreign[self.at].contains(&local.0) =>
            {
                if range.is_none() {
                    self.around.is_over = true;
                } else {
                    self.around.locals.insert(local.0, range);
                }
            }
            _ => {}
        }
    }

    /// What the expression gives, which was walked already.
    fn glance(&self, expression: &Expression) -> Range {
        match expression {
            Expression::Int(value) => Range::of(*value),
            Expression::Local(local) | Expression::Assign(local, _) => self.local(*local),
            Expression::At(_, value) | Expression::Unwrap(value) => self.glance(value),
            Expression::Count(_) | Expression::Size(_) | Expression::Places(_) | Expression::TextLength(_) => MOST,
            Expression::Field(_, class, field) => {
                self.fields[class.0][*field].map_or(Range::ALL, |cell| self.read(cell))
            }
            Expression::Binary(operator, Type::Int, one, other) => {
                self.glance(one).operate(*operator, self.glance(other)).0
            }
            _ => Range::ALL,
        }
    }
}

impl Value {
    const ANY: Self = Self { range: Range::ALL, held: None };

    const fn of(range: Range) -> Self {
        Self { range, held: None }
    }
}

impl Around {
    /// What is so whichever of the two ways the code came.
    fn or(&mut self, other: &Self) {
        if other.is_over {
            return;
        }
        if self.is_over {
            self.clone_from(other);
            return;
        }
        self.locals.retain(|local, range| {
            other.locals.get(local).is_some_and(|held| {
                *range = range.or(*held);

                true
            })
        });
    }
}

const fn is_collection(kind: Type) -> bool {
    matches!(kind, Type::List(_) | Type::Table { .. } | Type::Packed(_))
}

/// The locals that code which is not known writes.
fn foreign(function: &Function) -> HashSet<usize> {
    let mut foreign = HashSet::default();
    each_in(&function.body, &mut |node| {
        let is_own = matches!(
            node,
            Node::Expression(Expression::Assign(..) | Expression::Replace(..)) | Node::Statement(Statement::Set(..))
        );
        if !is_own && node.changes().is_none() {
            changed_by(node, &mut |local| _ = foreign.insert(local.0));
        }
    });

    foreign
}

/// The locals that the expression changes.
fn changed_in(expression: &Expression) -> Vec<usize> {
    let mut changed = Vec::new();
    each(expression, &mut |node| changed_by(node, &mut |local| changed.push(local.0)));

    changed
}

/// The numbers that the functions write, and those next to them, in order.
fn numbers(functions: &[Function]) -> Vec<i64> {
    let mut numbers = vec![0, 255, 0x10_FFFF, i64::from(i32::MIN), i64::from(i32::MAX), i64::from(u32::MAX)];
    for function in functions {
        each_in(&function.body, &mut |node| {
            if let Node::Expression(Expression::Int(value)) = node {
                numbers.extend([value.saturating_sub(1), *value, value.saturating_add(1)]);
            }
        });
    }
    numbers.sort_unstable();
    numbers.dedup();

    numbers
}

/// Whether the body leaves the loop it is of, and whether it goes on with the next turn from inside.
fn leaves(body: &[Statement]) -> (bool, bool) {
    let (mut breaks, mut continues) = (false, false);
    each_in(body, &mut |node| {
        if let Node::Statement(statement) = node {
            breaks |= matches!(statement, Statement::Break(_) | Statement::Goto(_));
            continues |= matches!(statement, Statement::Continue(_));
        }
    });

    (breaks, continues)
}

/// The comparison that holds where this one does not.
const fn opposite(operator: Binary) -> Option<Binary> {
    Some(match operator {
        Binary::Less => Binary::GreaterOrEqual,
        Binary::LessOrEqual => Binary::Greater,
        Binary::Greater => Binary::LessOrEqual,
        Binary::GreaterOrEqual => Binary::Less,
        Binary::Equal => Binary::NotEqual,
        Binary::NotEqual => Binary::Equal,
        _ => return None,
    })
}

/// The comparison of the two sides the other way around.
const fn turned(operator: Binary) -> Option<Binary> {
    Some(match operator {
        Binary::Less => Binary::Greater,
        Binary::LessOrEqual => Binary::GreaterOrEqual,
        Binary::Greater => Binary::Less,
        Binary::GreaterOrEqual => Binary::LessOrEqual,
        Binary::Equal | Binary::NotEqual => operator,
        _ => return None,
    })
}
