//! Which whole numbers the program's `int`s can be, and so which of its operators never overflow.
//!
//! An `int` operator throws where no `int` holds its result, which takes a check beside each. A program is compiled
//! whole, so the compiler sees every value that a local, a parameter, a field or a function's result is given. From
//! those it works out between which two numbers each of them always lies. A list's length, what a remainder leaves and
//! a loop's own number stay far from the ends of an `int`, and a sum of them needs no check.
//!
//! A number that goes up by one below another one stays an `int` too. One that nothing holds back keeps its check.

use mago_hash::HashMap;
use mago_hash::HashSet;

use super::borrow::Node;
use super::borrow::each;
use super::borrow::each_in;
use super::borrow::each_named;
use super::borrow::each_statement;
use super::borrow::each_written;
use super::borrow::without_site;
use super::families;
use super::letters;
use super::numbers;
use super::tally;
use super::turns::leaves;
use super::unused::finds_by_name;
use crate::mir::Binary;
use crate::mir::CaseValue;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::walk;
use crate::walk::Change;

/// The lowest and the highest number a value can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Span {
    pub low: i128,
    pub high: i128,
}

pub(super) const LOWEST: i128 = i64::MIN as i128;
pub(super) const HIGHEST: i128 = i64::MAX as i128;
/// More elements than any list, table or text has.
const LENGTHS: i128 = 1 << 47;
/// The highest index that a check ahead of a loop is worth asking for.
const NEAR: i128 = 1 << 20;
/// How often a bound moves by what it is given, before it goes on to the next of [`STOPS`].
const MOVES: u8 = 3;
const STOPS: [i128; 4] = [0, 1 << 31, LENGTHS, HIGHEST];
/// How often it then goes on to the next number that the function compares with, first.
const LIMITS: u8 = 6;

const WHOLE: Span = Span { low: LOWEST, high: HIGHEST };
/// A code point or a byte, and a number below 0 where there is none.
const POINT: Span = Span { low: -128, high: 0x001F_FFFF };
const LENGTH: Span = Span { low: 0, high: LENGTHS };

impl Span {
    const fn one(number: i64) -> Self {
        Self { low: number as i128, high: number as i128 }
    }

    fn with(self, other: Self) -> Self {
        Self { low: self.low.min(other.low), high: self.high.max(other.high) }
    }

    /// What of the span the other one holds too, or an end of it where there is nothing, as no code runs then.
    fn within(self, other: Self) -> Self {
        Self { low: self.low.max(other.low).min(self.high), high: self.high.min(other.high).max(self.low) }
    }

    /// What of the span an `int` holds, as an operator throws for the rest.
    fn held(self) -> Self {
        Self { low: self.low.clamp(LOWEST, HIGHEST), high: self.high.clamp(LOWEST, HIGHEST) }
    }

    /// The span of what is as far on the other side of 0.
    const fn turned(self) -> Self {
        Self { low: -self.high, high: -self.low }
    }

    fn fits(self) -> bool {
        self.low >= LOWEST && self.high <= HIGHEST
    }

    /// The farthest from 0 it goes.
    fn reach(self) -> i128 {
        self.low.abs().max(self.high.abs())
    }
}

/// What a local, a field or a result was given so far.
#[derive(Debug, Clone, Copy, Default)]
struct Cell {
    span: Option<Span>,
    rises: u8,
    falls: u8,
}

impl Cell {
    /// Adds what a write gives, and says whether that is new. `limits` are the numbers that the function which the local
    /// is of compares with, in order.
    fn takes(&mut self, given: Span, limits: &[i128]) -> bool {
        self.takes_within(given, limits, WHOLE)
    }

    /// As [`Self::takes`], of a number that the code never takes out of `all`.
    fn takes_within(&mut self, given: Span, limits: &[i128], all: Span) -> bool {
        let Some(span) = self.span else {
            self.span = Some(given);

            return true;
        };
        let least = span.with(given);
        let mut next = least;
        if next == span {
            return false;
        }
        if next.high > span.high {
            self.rises = self.rises.saturating_add(1);
            if self.rises > MOVES + LIMITS {
                next.high = STOPS.into_iter().find(|stop| *stop >= next.high).unwrap_or(HIGHEST);
            } else if self.rises > MOVES
                && let Some(limit) = limits.iter().find(|limit| **limit >= next.high)
            {
                next.high = *limit;
            } else if self.rises > MOVES {
                next.high = STOPS.into_iter().find(|stop| *stop >= next.high).unwrap_or(HIGHEST);
            }
        }
        if next.low < span.low {
            self.falls = self.falls.saturating_add(1);
            if self.falls > MOVES + LIMITS {
                next.low = STOPS.into_iter().map(|stop| -stop).find(|stop| *stop <= next.low).unwrap_or(LOWEST);
            } else if self.falls > MOVES
                && let Some(limit) = limits.iter().rev().find(|limit| **limit <= next.low)
            {
                next.low = *limit;
            } else if self.falls > MOVES {
                next.low = STOPS.into_iter().map(|stop| -stop).find(|stop| *stop <= next.low).unwrap_or(LOWEST);
            }
        }
        self.span = Some(next.within(all).with(least));

        true
    }
}

/// What the compiler knows of the program's numbers. The parts of the source are told apart by their address.
#[derive(Default)]
pub(super) struct Spans {
    /// The operators whose result every `int` they can meet holds.
    exact: HashSet<*const Expression>,
    /// The quotients and the remainders of a number that is not below 0 by one above it, and whether half an `int` holds
    /// both.
    natural: HashMap<*const Expression, bool>,
    /// The factors and the indexes that are never below 0.
    positive: HashSet<*const Expression>,
    /// The comparisons of a number in a field with a length, or with one in another field, where neither is below 0.
    /// LLVM knows as much of a local.
    unsigned: HashSet<*const Expression>,
    /// The highest that each index is which is never below 0 and never above [`NEAR`].
    near: HashMap<*const Expression, u64>,
    /// The indexes that a condition says their lists have.
    inside: HashSet<*const Expression>,
    /// The fields that hold less than any `int`.
    fields: HashMap<(usize, usize), Span>,
}

impl Spans {
    pub(super) fn of(program: &Program) -> Self {
        // PHP's code writes a field and calls a function by its name, and jumps into the middle of a body.
        let mut jumps = false;
        for function in &program.functions {
            each_in(&function.body, &mut |node| jumps |= matches!(node, Node::Statement(Statement::Label(_))));
        }
        if jumps || finds_by_name(program) || program.classes.iter().any(|class| class.numbered) {
            return Self::default();
        }
        let mut found = Finds::of(program);
        loop {
            found.changed = false;
            for id in 0..program.functions.len() {
                found.function(id);
            }
            if !found.changed {
                break;
            }
        }
        found.marks = Some(Self::default());
        for id in 0..program.functions.len() {
            found.function(id);
        }
        let mut spans = found.marks.unwrap_or_default();
        let fields = found.fields.into_iter().filter_map(|(field, cell)| Some((field, cell.span?)));
        spans.fields = fields.filter(|(_, span)| span.low > LOWEST || span.high < HIGHEST).collect();

        spans
    }

    /// Whether the operator never overflows.
    pub(super) fn is_exact(&self, operator: &Expression) -> bool {
        self.exact.contains(&std::ptr::from_ref(operator))
    }

    /// Whether half an `int` holds the two numbers the operator divides, where neither is below 0, and the second is not 0.
    pub(super) fn natural(&self, operator: &Expression) -> Option<bool> {
        self.natural.get(&std::ptr::from_ref(operator)).copied()
    }

    /// Whether the value, which an operator multiplies or is an index, is never below 0.
    pub(super) fn is_not_below_zero(&self, value: &Expression) -> bool {
        self.positive.contains(&std::ptr::from_ref(without_site(value)))
    }

    /// Whether the comparison is of a number in a field with a length or another field's, and neither is below 0.
    pub(super) fn is_unsigned(&self, comparison: &Expression) -> bool {
        self.unsigned.contains(&std::ptr::from_ref(comparison))
    }

    /// Whether a condition says that the list has the index.
    pub(super) fn is_inside(&self, index: &Expression) -> bool {
        self.inside.contains(&std::ptr::from_ref(index))
    }

    /// The highest that the index is, where that is known and near, and it is never below 0.
    pub(super) fn most(&self, index: &Expression) -> Option<u64> {
        self.near.get(&std::ptr::from_ref(index)).copied()
    }

    /// Between which numbers the field of the family always is, where that is less than any `int`.
    pub(super) fn field(&self, family: usize, field: usize) -> Option<Span> {
        self.fields.get(&(family, field)).copied()
    }
}

/// What conditions said of what is read.
#[derive(Clone, Default)]
struct Held<'program> {
    locals: Vec<(Local, Span)>,
    /// The numbers that a field or a list holds.
    reads: Vec<(&'program Expression, Span)>,
    /// The indexes that lists have, each with its list.
    inside: Vec<(&'program Expression, &'program Expression)>,
}

/// What some code changes.
struct Changes {
    locals: Vec<Local>,
    /// Whether it may change what a field or a list holds.
    stirs: bool,
}

impl Changes {
    /// Of the code that `walk` reads.
    fn of(walk: impl FnOnce(&mut dyn FnMut(Node<'_>))) -> Self {
        let mut changes = Self { locals: Vec::new(), stirs: false };
        walk(&mut |node| {
            each_written(node, &mut |local| changes.locals.push(local));
            changes.stirs |= stirs(node);
        });

        changes
    }

    /// Whether it may change what the expression reads.
    fn changes(&self, read: &Expression) -> bool {
        let mut changed = false;
        each(read, &mut |node| {
            changed |= self.stirs && !matches!(node, Node::Expression(Expression::Local(_) | Expression::Int(_)));
            each_named(node, &mut |local| changed |= self.locals.contains(&local));
        });

        changed
    }
}

struct Finds<'program> {
    program: &'program Program,
    families: Vec<usize>,
    locals: Vec<Vec<Cell>>,
    results: Vec<Cell>,
    fields: HashMap<(usize, usize), Cell>,
    /// What the conditions around the code say of what no code has changed since.
    held: Held<'program>,
    /// Whether what a field or a list holds stays until some code of the same function changes it: no other thread runs,
    /// and no code runs as an object is let go of.
    stays: bool,
    /// The locals of each function that code outside of it can write.
    lent: Vec<Vec<Local>>,
    /// The numbers that each function compares with.
    limits: Vec<Vec<i128>>,
    /// What each local was given by any write but one that steps it.
    bases: Vec<Vec<Cell>>,
    steps: Vec<tally::Steps<'program>>,
    /// The function whose body is read.
    at: usize,
    changed: bool,
    /// What is found of each operator, once every span is.
    marks: Option<Spans>,
}

/// How many places name each function.
struct Mentions(Vec<usize>);

impl Change for Mentions {
    fn function(&mut self, function: &mut FunctionId) {
        self.0[function.0] += 1;
    }
}

/// Whether what a value of the type holds is known: the number, or every number in the list, at any depth.
const fn is_known(kind: Type) -> bool {
    matches!(kind, Type::Int | Type::MaybeInt | Type::List(_) | Type::Numbers(_))
}

/// sharp/runtime's functions that make a list of no element.
pub(super) const EMPTY: [&str; 4] = ["sharp_list_room_", "sharp_list_most_", "sharp_list_counted_", "sharp_list_some_"];
/// Those that give what the list, their first operand, holds, in another order or in part.
const SAME: [&str; 6] = [
    "sharp_list_slice_",
    "sharp_list_chunk_",
    "sharp_list_reversed_",
    "sharp_list_sorted_",
    "sharp_list_copy_",
    "sharp_list_distinct_",
];
/// Those that change a list, and put in it only what they are given.
const CHANGES: [&str; 6] = [
    "sharp_list_insert_",
    "sharp_list_extend_",
    "sharp_list_set_",
    "sharp_list_remove_",
    "sharp_list_clear_",
    "sharp_list_fit_",
];
/// Those that give the next part of the list that is their first operand, and change the place they read it from.
pub(super) const PARTS: [&str; 2] = ["sharp_list_next_chunk_", "sharp_list_next_window_"];

pub(super) fn is_of(symbol: &str, starts: &[&str]) -> bool {
    starts.iter().any(|start| symbol.starts_with(start))
}

impl<'program> Finds<'program> {
    fn of(program: &'program Program) -> Self {
        let families = families(&program.classes);
        let mut fields: HashMap<(usize, usize), Cell> = HashMap::default();
        for (class, family) in program.classes.iter().zip(&families) {
            for (field, kind) in class.fields.iter().enumerate().filter(|(_, kind)| is_known(**kind)) {
                let cell: &mut Cell = fields.entry((*family, field)).or_default();
                if matches!(kind, Type::Int | Type::Numbers(_)) {
                    cell.takes(Span::one(0), &[]);
                }
            }
            for values in &class.cases {
                for (field, value) in values.iter().enumerate() {
                    if let CaseValue::Int(number) = value {
                        fields.entry((*family, field)).or_default().takes(Span::one(*number), &[]);
                    }
                }
            }
        }
        let mut found = Self {
            program,
            families,
            locals: program.functions.iter().map(|function| vec![Cell::default(); function.locals.len()]).collect(),
            results: vec![Cell::default(); program.functions.len()],
            fields,
            held: Held::default(),
            stays: !program.classes.iter().any(|class| class.destructs) && !runs_beside(program),
            lent: program.functions.iter().map(lent).collect(),
            limits: program.functions.iter().map(limits).collect(),
            bases: Vec::new(),
            steps: program.functions.iter().map(tally::Steps::of).collect(),
            at: 0,
            changed: false,
            marks: None,
        };
        let open = called_from_elsewhere(program);
        for (id, function) in program.functions.iter().enumerate() {
            let set_first = set_first(function);
            for (local, kind) in function.locals.iter().enumerate().filter(|(_, kind)| is_known(**kind)) {
                let first = if set_first[local] {
                    None
                } else if local >= function.parameters {
                    // A local holds 0 before its first write.
                    matches!(kind, Type::Int | Type::Numbers(_)).then_some(Span::one(0))
                } else if open[id] {
                    Some(WHOLE)
                } else {
                    None
                };
                if let Some(first) = first {
                    found.locals[id][local].takes(first, &[]);
                }
            }
        }
        found.bases.clone_from(&found.locals);

        found
    }

    fn function(&mut self, id: usize) {
        self.at = id;
        self.held = Held::default();
        self.statements(&self.program.functions[id].body);
    }

    /// Reads the statements. What the conditions around them say of a local holds until one of them writes it.
    fn statements(&mut self, statements: &'program [Statement]) {
        for statement in statements {
            let written = Changes::of(|found| each_statement(statement, found));
            match statement {
                Statement::If { condition, then, otherwise } => {
                    let changed = Changes::of(|found| each(condition, found));
                    self.forget(&changed);
                    self.expression(condition);
                    self.had(|found| each(condition, found), &changed);
                    let around = self.held.clone();
                    for (body, holds) in [(then, true), (otherwise, false)] {
                        self.says(condition, holds);
                        self.statements(body);
                        self.held.clone_from(&around);
                    }
                    self.forget(&written);
                    // What runs after a branch that leaves is what the other one leads to.
                    if then.last().is_some_and(leaves) && !writes(otherwise, condition) {
                        self.says(condition, false);
                    } else if otherwise.last().is_some_and(leaves) && !writes(then, condition) {
                        self.says(condition, true);
                    }
                }
                Statement::Loop { condition, body, step, test_first } => {
                    self.forget(&written);
                    let around = self.held.clone();
                    self.expression(condition);
                    if *test_first {
                        self.says(condition, true);
                    }
                    let first = self.held.clone();
                    self.statements(body);
                    // A turn goes on to the step from any place in it.
                    self.held = first;
                    self.forget(&Changes::of(|found| each_in(body, found)));
                    self.statements(step);
                    self.held = around;
                    // Where no turn leaves the loop itself, only its condition ends it.
                    if *test_first && !breaks(body, 0) && !breaks(step, 0) {
                        self.says(condition, false);
                    }
                }
                Statement::Try { body, catches, finally } => {
                    self.forget(&written);
                    self.node(Node::Statement(statement));
                    let around = self.held.clone();
                    let parts = catches.iter().map(|catch| &catch.body);
                    for part in std::iter::once(body).chain(parts).chain([finally]) {
                        self.statements(part);
                        self.held.clone_from(&around);
                    }
                }
                statement => {
                    self.forget(&changes_before_it_stores(statement));
                    if let Statement::Set(_, value) | Statement::Evaluate(value) | Statement::Return(Some(value)) =
                        statement
                    {
                        self.node(Node::Statement(statement));
                        self.expression(value);
                    } else {
                        let mut nodes = Vec::new();
                        each_statement(statement, &mut |node| nodes.push(node));
                        for node in nodes {
                            self.node(node);
                        }
                    }
                    self.forget(&written);
                    self.had(|found| each_statement(statement, found), &written);
                }
            }
        }
    }

    /// Keeps that each index at which the code that `walk` reads read an element is one that a list had, as it throws for
    /// any other. That is no statement with others in it.
    fn had(&mut self, walk: impl FnOnce(&mut dyn FnMut(Node<'program>)), written: &Changes) {
        let (mut indexes, mut may_skip, mut statements) = (Vec::new(), false, 0);
        walk(&mut |node| match node {
            Node::Expression(Expression::Index(_, index, _) | Expression::SetElement(_, index, _)) => {
                indexes.push(without_site(index));
            }
            Node::Expression(
                Expression::And(..)
                | Expression::Or(..)
                | Expression::Conditional(..)
                | Expression::Around(..)
                | Expression::Leave(..),
            ) => may_skip = true,
            Node::Statement(_) => statements += 1,
            _ => {}
        });
        may_skip |= statements > 1;
        if !may_skip {
            for index in indexes {
                self.keep(index, Span { low: 0, high: LENGTHS }, written);
            }
        }
    }

    /// Drops what the conditions said of what changes.
    fn forget(&mut self, changes: &Changes) {
        self.held.locals.retain(|(local, _)| !changes.locals.contains(local));
        self.held.reads.retain(|(read, _)| !changes.changes(read));
        self.held.inside.retain(|(index, list)| !changes.changes(index) && !changes.changes(list) && !changes.stirs);
    }

    /// Keeps what it says of each local that the condition is true, or that it is not.
    fn says(&mut self, condition: &'program Expression, is_true: bool) {
        let written = Changes::of(|found| each(condition, found));
        let (operator, left, right) = match without_site(condition) {
            Expression::Binary(operator, Type::Int, left, right) => (*operator, left, right),
            Expression::And(first, second) if is_true => {
                self.says(first, true);
                self.forget(&Changes::of(|found| each(second, found)));
                return self.says(second, true);
            }
            Expression::Or(first, second) if !is_true => {
                self.says(first, false);
                self.forget(&Changes::of(|found| each(second, found)));
                return self.says(second, false);
            }
            Expression::Unary(Unary::Not, condition) => return self.says(condition, !is_true),
            _ => return,
        };
        let operator = match (operator, is_true) {
            (Binary::Less, false) => Binary::GreaterOrEqual,
            (Binary::LessOrEqual, false) => Binary::Greater,
            (Binary::Greater, false) => Binary::LessOrEqual,
            (Binary::GreaterOrEqual, false) => Binary::Less,
            (Binary::NotEqual, false) => Binary::Equal,
            (Binary::Equal, false) | (Binary::NotEqual, true) => return self.differ(left, right, &written),
            (operator, _) => operator,
        };
        let turned = match operator {
            Binary::Less => Binary::Greater,
            Binary::LessOrEqual => Binary::GreaterOrEqual,
            Binary::Greater => Binary::Less,
            Binary::GreaterOrEqual => Binary::LessOrEqual,
            Binary::Equal => Binary::Equal,
            _ => return,
        };
        for (side, operator, other) in [(left, operator, right), (right, turned, left)] {
            let side = without_site(side);
            if operator == Binary::Less
                && let Expression::Count(list) = without_site(other)
                && self.is_steady(side, &written)
                && self.is_steady(list, &written)
                && self.span(side).is_some_and(|index| index.low >= 0)
            {
                self.held.inside.push((side, without_site(list)));
            }
            let Some(other) = self.span(other) else {
                continue;
            };
            let held = match operator {
                Binary::Less => Span { low: LOWEST, high: other.high - 1 },
                Binary::LessOrEqual => Span { low: LOWEST, high: other.high },
                Binary::Greater => Span { low: other.low + 1, high: HIGHEST },
                Binary::Equal => other,
                _ => Span { low: other.low, high: HIGHEST },
            };
            self.keep(side, held, &written);
        }
    }

    /// Keeps that what is read there is between the numbers, where nothing has changed it since.
    fn keep(&mut self, read: &'program Expression, span: Span, written: &Changes) {
        match read {
            Expression::Local(local) => {
                if !written.locals.contains(local) && !self.lent[self.at].contains(local) {
                    self.held.locals.push((*local, span));
                }
            }
            Expression::Field(..) | Expression::Index(..) if self.is_steady(read, written) => {
                self.held.reads.push((read, span));
            }
            _ => {}
        }
    }

    /// Whether the expression gives the same until some code changes what it reads, and `written` changes none of that.
    fn is_steady(&self, read: &Expression, written: &Changes) -> bool {
        let is_read = match without_site(read) {
            Expression::Int(_) => true,
            Expression::Local(local) => !self.lent[self.at].contains(local),
            Expression::Field(object, class, index) => {
                let late = &self.program.classes[class.0].late;

                self.stays && !late.iter().any(|unset| unset.field == *index) && self.is_steady(object, written)
            }
            Expression::Index(list, index, _) => {
                self.stays && self.is_steady(list, written) && self.is_steady(index, written)
            }
            Expression::Binary(Binary::Add | Binary::Subtract, Type::Int, one, two) => {
                self.is_steady(one, written) && self.is_steady(two, written)
            }
            _ => false,
        };

        is_read && !written.changes(read)
    }

    /// Keeps that the two are not the same number: one that is an end of what the other can be is none of it.
    fn differ(&mut self, left: &'program Expression, right: &'program Expression, written: &Changes) {
        for (side, other) in [(left, right), (right, left)] {
            let (side, Expression::Int(number)) = (without_site(side), without_site(other)) else {
                continue;
            };
            let (number, Some(span)) = (i128::from(*number), self.span(side)) else {
                continue;
            };
            let held = if span.high == number {
                Span { low: LOWEST, high: number - 1 }
            } else if span.low == number {
                Span { low: number + 1, high: HIGHEST }
            } else {
                continue;
            };
            self.keep(side, held, written);
        }
    }

    /// Reads the expression. What the first part of an `&&`, an `||` or a choice says holds in what runs after it.
    fn expression(&mut self, expression: &'program Expression) {
        if let Expression::And(first, second) | Expression::Or(first, second) = without_site(expression) {
            self.expression(first);
            let around = self.held.clone();
            self.says(first, matches!(without_site(expression), Expression::And(..)));
            self.forget(&Changes::of(|found| each(second, found)));
            self.expression(second);
            self.held = around;
            return;
        }
        if let Expression::Conditional(condition, then, otherwise) = without_site(expression) {
            self.expression(condition);
            let around = self.held.clone();
            for (part, holds) in [(then, true), (otherwise, false)] {
                self.says(condition, holds);
                self.forget(&Changes::of(|found| each(part, found)));
                self.expression(part);
                self.held.clone_from(&around);
            }
            return;
        }
        let mut nodes = Vec::new();
        each(expression, &mut |node| nodes.push(node));
        for node in nodes {
            self.node(node);
        }
    }

    fn node(&mut self, node: Node<'program>) {
        if let Node::Expression(expression) = node {
            self.mark(expression);
        }
        if let Node::Expression(Expression::Index(_, index, _) | Expression::SetElement(_, index, _)) = node
            && self.marks.is_some()
            && let Some(span) = self.span(index).filter(|span| span.low >= 0)
            && let Some(marks) = &mut self.marks
        {
            marks.positive.insert(std::ptr::from_ref(without_site(index)));
            if let Some(most) = u64::try_from(span.high).ok().filter(|_| span.high <= NEAR) {
                marks.near.insert(std::ptr::from_ref(index), most);
            }
        }
        if let Node::Expression(Expression::Index(list, index, _)) = node
            && self.held.inside.iter().any(|(held, of)| is_same(held, index) && is_same(of, list))
            && let Some(marks) = &mut self.marks
        {
            marks.inside.insert(std::ptr::from_ref(index));
        }
        match node {
            Node::Expression(Expression::Assign(local, value) | Expression::Replace(local, value)) => {
                self.write(*local, value);
            }
            Node::Statement(Statement::Set(local, value)) => self.write(*local, value),
            Node::Expression(Expression::NextEntry(_, place)) => self.give(*place, Some(LENGTH)),
            Node::Expression(Expression::SetField(_, class, field, value)) => {
                self.write_field(class.0, *field, value);
            }
            Node::Expression(Expression::Initialize(_, class, values)) => {
                for (field, value) in values {
                    self.write_field(class.0, *field, value);
                }
            }
            Node::Expression(Expression::Call(function, values)) => self.pass(function.0, 0, values, None),
            Node::Expression(Expression::New(_, function, values)) => self.pass(function.0, 1, values, None),
            Node::Expression(Expression::Parallel(function, values, count)) => {
                let index = self.span(count).map(|count| Span { low: 0, high: count.high.max(0) });
                self.pass(function.0, 0, values, Some(index));
            }
            Node::Statement(Statement::Return(Some(value))) => {
                if self.program.functions[self.at].returns.is_some_and(is_known)
                    && let Some(given) = self.span(value)
                {
                    self.changed |= self.results[self.at].takes(given, &self.limits[self.at]);
                }
            }
            Node::Expression(Expression::SetElement(place, _, value)) => self.fill(place, std::slice::from_ref(value)),
            Node::Statement(Statement::Append(place, value)) => self.fill(place, std::slice::from_ref(value)),
            Node::Expression(Expression::Mutate(symbol, place, values, _)) if is_of(symbol, &CHANGES) => {
                self.fill(place, values);
            }
            node => {
                if let Node::Expression(Expression::TypedJson(_, plan, _)) = node {
                    for planned in &plan.classes {
                        let family = self.families[planned.class.0];
                        for field in 0..self.program.classes[planned.class.0].fields.len() {
                            if let Some(cell) = self.fields.get_mut(&(family, field)) {
                                self.changed |= cell.takes(WHOLE, &[]);
                            }
                        }
                    }
                }
                if let Node::Expression(
                    Expression::Mutate(_, place, ..)
                    | Expression::Put(place, ..)
                    | Expression::Remove(place, ..)
                    | Expression::SetElement(place, ..),
                ) = node
                    && let Place::Field(_, class, field) = root(place)
                    && let Some(cell) = self.fields.get_mut(&(self.families[class.0], *field))
                {
                    self.changed |= cell.takes(WHOLE, &[]);
                }
                let mut written = Vec::new();
                each_written(node, &mut |local| written.push(local));
                for local in written {
                    self.give(local, Some(WHOLE));
                }
            }
        }
    }

    /// Gives what the values hold to the local or the field that holds the list at the place.
    fn fill(&mut self, place: &Place, values: &'program [Expression]) {
        for value in values {
            let Some(given) = self.span(value) else {
                continue;
            };
            match root(place) {
                Place::Field(_, class, field) => self.give_field(class.0, *field, given),
                Place::Local(local) => self.give(*local, Some(given)),
                Place::Element(..) => {}
            }
        }
    }

    fn write(&mut self, local: Local, value: &'program Expression) {
        if tally::step(local, value).is_some()
            && let Some(given) = self.span(value)
        {
            let all = self.stepped(local).unwrap_or(WHOLE);
            let cell = &mut self.locals[self.at][local.0];
            self.changed |= cell.takes_within(given.within(all), &self.limits[self.at], all);
        } else if self.kind(local).is_some_and(is_known) {
            let given = self.span(value);
            self.give(local, given);
        }
    }

    fn give(&mut self, local: Local, given: Option<Span>) {
        if self.kind(local).is_some_and(is_known)
            && let Some(given) = given
        {
            self.changed |= self.bases[self.at][local.0].takes(given, &self.limits[self.at]);
            self.changed |= self.locals[self.at][local.0].takes(given, &self.limits[self.at]);
        }
    }

    /// Between which numbers the local is after every step the function takes it by, or none where a loop around one of
    /// them may turn without end.
    fn stepped(&mut self, local: Local) -> Option<Span> {
        // What a condition says around one step is not so at another.
        let held = std::mem::take(&mut self.held);
        let steps = &self.steps[self.at];
        let all = self.bases[self.at][local.0].span.and_then(|base| {
            steps.of_local(local).try_fold(base, |all, step| {
                let times = steps.times(step, &|number| self.span(number))?;
                let by = self.span(step.by).unwrap_or(Span::one(0));
                let by = if step.is_down { by.turned() } else { by };

                Some(Span { low: all.low + by.low.min(0) * times, high: all.high + by.high.max(0) * times })
            })
        });
        self.held = held;

        all
    }

    fn write_field(&mut self, class: usize, field: usize, value: &'program Expression) {
        if let Some(given) = self.span(value) {
            self.give_field(class, field, given);
        }
    }

    fn give_field(&mut self, class: usize, field: usize, given: Span) {
        if self.program.classes[class].fields.get(field).copied().is_some_and(is_known) {
            self.changed |= self.fields.entry((self.families[class], field)).or_default().takes(given, &[]);
        }
    }

    /// Gives the values to the function's parameters from `first` on, then `last`.
    fn pass(&mut self, function: usize, first: usize, values: &'program [Expression], last: Option<Option<Span>>) {
        let called = &self.program.functions[function];
        let given: Vec<Option<Span>> = values.iter().map(|value| self.span(value)).chain(last).collect();
        for parameter in first..called.parameters {
            if is_known(called.locals[parameter]) {
                let given = given.get(parameter - first).copied().unwrap_or(Some(WHOLE));
                if let Some(given) = given {
                    self.changed |= self.bases[function][parameter].takes(given, &self.limits[function]);
                    self.changed |= self.locals[function][parameter].takes(given, &self.limits[function]);
                }
            }
        }
    }

    fn kind(&self, local: Local) -> Option<Type> {
        self.program.functions[self.at].locals.get(local.0).copied()
    }

    /// Which numbers the expression can give, or none where it gives none.
    fn span(&self, expression: &Expression) -> Option<Span> {
        let span = self.given(expression)?;
        if !matches!(expression, Expression::Field(..) | Expression::Index(..)) {
            return Some(span);
        }
        let said = self.held.reads.iter().filter(|(read, _)| is_same(read, expression));

        Some(said.fold(span, |span, (_, held)| span.within(*held)))
    }

    /// As [`Self::span`], whatever the conditions say of a field or an element.
    fn given(&self, expression: &Expression) -> Option<Span> {
        Some(match expression {
            Expression::Int(number) => Span::one(*number),
            Expression::Local(local) | Expression::Replace(local, _) => {
                if !self.kind(*local).is_some_and(is_known) {
                    return Some(WHOLE);
                }
                let span = self.locals[self.at][local.0].span?;
                let said = self.held.locals.iter().filter(|(held, _)| held == local);

                said.fold(span, |span, (_, held)| span.within(*held))
            }
            Expression::Assign(_, value)
            | Expression::SetField(.., value)
            | Expression::Then(_, value)
            | Expression::At(_, value)
            | Expression::Called(_, value)
            | Expression::Gave(_, value)
            | Expression::Around(_, value, _)
            | Expression::Some(value)
            | Expression::Unwrap(value) => return self.span(value),
            Expression::Within(index, _) => {
                let index = self.span(index)?;

                Span { low: index.low.clamp(0, LENGTHS), high: index.high.clamp(0, LENGTHS) }
            }
            Expression::List(_, values) | Expression::Fixed(_, values) | Expression::Numbers(_, values) => {
                return self.every(values);
            }
            Expression::ListJoin(_, first, second) => return joined(self.span(first), self.span(second)),
            Expression::Index(list, _, kind) | Expression::Held(list, _, kind) | Expression::Find(list, _, kind)
                if is_known(*kind) =>
            {
                return self.span(list);
            }
            Expression::Number(numbers, _) => return self.span(numbers),
            Expression::Runtime(symbol, _, _) | Expression::Given(symbol, _, _) if is_of(symbol, &EMPTY) => {
                return None;
            }
            Expression::Runtime(symbol, _, values)
            | Expression::Given(symbol, _, values)
            | Expression::Mutate(symbol, _, values, _)
                if is_of(symbol, &SAME) || is_of(symbol, &PARTS) =>
            {
                return values.first().map_or(Some(WHOLE), |list| self.span(list));
            }
            Expression::Mutate(symbol, place, _, Some(kind))
                if is_known(*kind)
                    && (symbol.starts_with("sharp_list_remove_at_") || symbol.starts_with("sharp_list_set_")) =>
            {
                match root(place) {
                    Place::Local(local) => self.locals[self.at][local.0].span?,
                    Place::Field(_, class, field) => {
                        self.fields.get(&(self.families[class.0], *field)).map_or(Some(WHOLE), |cell| cell.span)?
                    }
                    Place::Element(..) => WHOLE,
                }
            }
            Expression::Count(_) | Expression::Size(_) | Expression::ArrayCount(_) | Expression::TextLength(_) => {
                LENGTH
            }
            Expression::Runtime(numbers::ABSOLUTE, _, values) => {
                let value = self.span(values.first()?)?;
                let low = if value.low > 0 { value.low } else { value.high.min(0).abs() };

                if value.low == LOWEST { WHOLE } else { Span { low, high: value.reach() } }
            }
            Expression::Runtime(symbol @ (numbers::GREATER | numbers::LESSER), _, values) => {
                let (first, second) = (self.span(values.first()?)?, self.span(values.get(1)?)?);
                let chosen = if *symbol == numbers::GREATER { i128::max } else { i128::min };

                Span { low: chosen(first.low, second.low), high: chosen(first.high, second.high) }
            }
            Expression::Runtime("sharp_strlen" | "sharp_mb_strlen", ..) => LENGTH,
            Expression::Runtime(letters::BYTE | letters::FIRST_POINT | letters::POINT, ..) => POINT,
            Expression::Field(_, class, field) => {
                self.fields.get(&(self.families[class.0], *field)).map_or(Some(WHOLE), |cell| cell.span)?
            }
            Expression::Call(function, _) => {
                let called = &self.program.functions[function.0];
                if called.asynchronous || called.yields.is_some() {
                    return Some(WHOLE);
                }
                self.results[function.0].span?
            }
            Expression::Conditional(_, first, second) => return joined(self.span(first), self.span(second)),
            Expression::Unary(Unary::NegateInt, value) => self.span(value)?.turned().held(),
            Expression::Unary(Unary::BitwiseNot, value) => {
                let value = self.span(value)?;

                Span { low: -value.high - 1, high: -value.low - 1 }
            }
            Expression::Binary(operator, Type::Int, first, second) => {
                let (first, second) = (self.span(first)?, self.span(second)?);

                between(*operator, first, second).held()
            }
            Expression::Null(_) | Expression::Throw(..) | Expression::Leave(..) => return None,
            _ => WHOLE,
        })
    }

    /// Between which numbers the values are, or none where there is none.
    fn every(&self, values: &[Expression]) -> Option<Span> {
        values.iter().fold(None, |span, value| joined(span, self.span(value)))
    }

    /// Keeps what is known of the operator, once every span is found.
    fn mark(&mut self, expression: &'program Expression) {
        if self.marks.is_none() {
            return;
        }
        let (exact, natural) = match expression {
            Expression::Unary(Unary::NegateInt, value) => {
                (self.span(value).is_some_and(|value| value.low > LOWEST), None)
            }
            Expression::Binary(operator, Type::Int, one, two) => {
                let (Some(first), Some(second)) = (self.span(one), self.span(two)) else {
                    return;
                };
                if let (Binary::Multiply, Some(marks)) = (operator, &mut self.marks) {
                    let factors = [(one, first), (two, second)].into_iter().filter(|(_, span)| span.low >= 0);
                    marks.positive.extend(factors.map(|(factor, _)| std::ptr::from_ref(without_site(factor))));
                }
                let is_field = |side: &Expression| matches!(without_site(side), Expression::Field(..));
                let is_length = |side: &Expression| {
                    matches!(
                        without_site(side),
                        Expression::Count(_) | Expression::TextLength(_) | Expression::Field(..)
                    )
                };
                let is_end = is_field(one) && is_length(two) || is_length(one) && is_field(two);
                if let (Binary::Less | Binary::LessOrEqual | Binary::Greater | Binary::GreaterOrEqual, Some(marks)) =
                    (operator, &mut self.marks)
                    && is_end
                    && first.low >= 0
                    && second.low >= 0
                {
                    marks.unsigned.insert(std::ptr::from_ref(expression));
                }
                match operator {
                    Binary::Add | Binary::Subtract | Binary::Multiply => {
                        (between(*operator, first, second).fits(), None)
                    }
                    Binary::Divide | Binary::Remainder => {
                        let most = u32::MAX.into();
                        (false, (first.low >= 0 && second.low > 0).then_some(first.high <= most && second.high <= most))
                    }
                    _ => return,
                }
            }
            _ => return,
        };
        if let Some(marks) = &mut self.marks {
            if exact {
                marks.exact.insert(std::ptr::from_ref(expression));
            }
            if let Some(is_half) = natural {
                marks.natural.insert(std::ptr::from_ref(expression), is_half);
            }
        }
    }
}

/// The functions that other code than a call the source writes may run, with any values.
pub(super) fn called_from_elsewhere(program: &Program) -> Vec<bool> {
    let mut mentions = Mentions(vec![0; program.functions.len()]);
    let mut calls = vec![0usize; program.functions.len()];
    for function in &program.functions {
        walk::statements(&mut function.body.clone(), &mut mentions);
        each_in(&function.body, &mut |node| {
            if let Node::Expression(
                Expression::Call(called, _) | Expression::New(_, called, _) | Expression::Parallel(called, ..),
            ) = node
            {
                calls[called.0] += 1;
            }
        });
    }
    let mut open: Vec<bool> = mentions.0.iter().zip(&calls).map(|(named, called)| named != called).collect();
    let mut opens = |function: FunctionId| open[function.0] = true;
    opens(program.main);
    if let Some(worker) = program.worker {
        opens(worker.start);
        opens(worker.stop);
    }
    for class in &program.classes {
        class.methods.iter().flatten().copied().for_each(&mut opens);
        class.keyed.iter().for_each(|(equals, hash)| {
            opens(*equals);
            opens(*hash);
        });
    }

    open
}

/// Whether the program runs code of its own beside other code of its own.
fn runs_beside(program: &Program) -> bool {
    let mut found = false;
    for function in &program.functions {
        each_in(&function.body, &mut |node| found |= matches!(node, Node::Expression(Expression::Parallel(..))));
    }

    found
}

/// Whether the node may change what a field or a list holds, or run code that does.
fn stirs(node: Node<'_>) -> bool {
    match node {
        Node::Begin | Node::End => false,
        Node::Statement(statement) => !matches!(
            statement,
            Statement::Line(_)
                | Statement::Set(..)
                | Statement::Evaluate(_)
                | Statement::If { .. }
                | Statement::Loop { .. }
                | Statement::Break(_)
                | Statement::Continue(_)
                | Statement::Return(_)
                | Statement::Throw(_)
                | Statement::End(_)
        ),
        Node::Expression(expression) => !matches!(
            expression,
            Expression::Int(_)
                | Expression::Float(_)
                | Expression::Bool(_)
                | Expression::Text(_)
                | Expression::Null(_)
                | Expression::Local(_)
                | Expression::At(..)
                | Expression::Assign(..)
                | Expression::Replace(..)
                | Expression::Unary(..)
                | Expression::Binary(..)
                | Expression::And(..)
                | Expression::Or(..)
                | Expression::Conditional(..)
                | Expression::Then(..)
                | Expression::Field(..)
                | Expression::Index(..)
                | Expression::Count(_)
                | Expression::TextLength(_)
                | Expression::Within(..)
                | Expression::Numbers(..)
                | Expression::Number(..)
                | Expression::IsNull(_)
                | Expression::IntToFloat(_)
                | Expression::FloatToInt(_)
                | Expression::IntToText(_)
                | Expression::Join(_)
                | Expression::Runtime(..)
                | Expression::Called(..)
                | Expression::Gave(..)
                | Expression::Around(..)
                | Expression::Some(_)
                | Expression::Unwrap(_)
        ),
    }
}

/// Whether the two read the same, which is a local, a field, an element, or a number beside one.
fn is_same(one: &Expression, other: &Expression) -> bool {
    match (without_site(one), without_site(other)) {
        (Expression::Int(one), Expression::Int(other)) => one == other,
        (Expression::Local(one), Expression::Local(other)) => one == other,
        (Expression::Field(one, class, index), Expression::Field(other, of, at)) => {
            class == of && index == at && is_same(one, other)
        }
        (Expression::Index(one, index, _), Expression::Index(other, at, _)) => {
            is_same(one, other) && is_same(index, at)
        }
        (Expression::Binary(operator, _, one, by), Expression::Binary(as_well, _, other, and)) => {
            operator == as_well && is_same(one, other) && is_same(by, and)
        }
        _ => false,
    }
}

/// The locals that what `walk` reads writes.
fn written_in(walk: impl FnOnce(&mut dyn FnMut(Node<'_>))) -> Vec<Local> {
    let mut written = Vec::new();
    walk(&mut |node| each_written(node, &mut |local| written.push(local)));

    written
}

/// Whether the statements write a local the condition reads.
fn writes(statements: &[Statement], condition: &Expression) -> bool {
    let written = written_in(|found| each_in(statements, found));
    let mut reads = false;
    each(condition, &mut |node| each_named(node, &mut |local| reads |= written.contains(&local)));

    reads
}

/// What the statement changes while it works out what it stores, which is all it changes where it is no store.
fn changes_before_it_stores(statement: &Statement) -> Changes {
    let stored = match statement {
        Statement::Set(_, value) => vec![value],
        Statement::Evaluate(value) => match without_site(value) {
            Expression::Assign(_, value) => vec![value.as_ref()],
            Expression::SetField(object, _, _, value) => vec![object.as_ref(), value.as_ref()],
            value => vec![value],
        },
        statement => return Changes::of(|found| each_statement(statement, found)),
    };

    Changes::of(|found| stored.into_iter().for_each(|value| each(value, found)))
}

/// The numbers that the function's comparisons name, and those beside them, in order.
fn limits(function: &Function) -> Vec<i128> {
    let mut limits = Vec::new();
    each_in(&function.body, &mut |node| {
        if let Node::Expression(Expression::Binary(
            Binary::Less
            | Binary::LessOrEqual
            | Binary::Greater
            | Binary::GreaterOrEqual
            | Binary::Equal
            | Binary::NotEqual,
            Type::Int,
            one,
            two,
        )) = node
        {
            for side in [one, two] {
                if let Expression::Int(number) = without_site(side) {
                    let number = i128::from(*number);
                    limits.extend([number - 1, number, number + 1].map(|limit| limit.clamp(LOWEST, HIGHEST)));
                }
            }
        }
    });
    limits.sort_unstable();
    limits.dedup();

    limits
}

/// Whether one of the statements may leave the loop that is that many loops outside of them.
fn breaks(statements: &[Statement], outside: usize) -> bool {
    statements.iter().any(|statement| {
        let mut found = false;
        let mut looks = |node: Node<'_>| found |= matches!(node, Node::Statement(Statement::Break(_)));
        match statement {
            Statement::If { condition, then, otherwise } => {
                each(condition, &mut looks);
                found || breaks(then, outside) || breaks(otherwise, outside)
            }
            Statement::Loop { condition, body, step, .. } => {
                each(condition, &mut looks);
                found || breaks(body, outside + 1) || breaks(step, outside + 1)
            }
            Statement::Break(out) => *out == outside,
            statement => {
                each_statement(statement, &mut looks);
                found
            }
        }
    })
}

/// The locals whose place the function gives away, or shares with the program's globals.
fn lent(function: &Function) -> Vec<Local> {
    let mut lent = Vec::new();
    each_in(&function.body, &mut |node| match node {
        Node::Expression(Expression::Address(local)) => lent.push(*local),
        Node::Statement(Statement::Global(globals)) => lent.extend(globals.iter().map(|(_, local)| *local)),
        _ => {}
    });

    lent
}

/// Which locals nothing names before the statement that first sets them, nor outside of the block it stands in.
fn set_first(function: &Function) -> Vec<bool> {
    let mut place = 0usize;
    // Where each local is first and last named, and where the block that sets it there ends.
    let mut named: Vec<Option<(usize, usize)>> = vec![None; function.locals.len()];
    let mut ends: Vec<Option<usize>> = vec![None; function.locals.len()];
    let mut blocks: Vec<Vec<usize>> = Vec::new();
    each_in(&function.body, &mut |node| {
        place += 1;
        match node {
            Node::Begin => blocks.push(Vec::new()),
            Node::End => blocks.pop().into_iter().flatten().for_each(|local| ends[local] = Some(place)),
            Node::Statement(Statement::Set(local, value)) if named[local.0].is_none() => {
                let mut reads = false;
                each(value, &mut |node| each_named(node, &mut |read| reads |= read == *local));
                if let Some(block) = blocks.last_mut().filter(|_| !reads) {
                    block.push(local.0);
                }
            }
            _ => {}
        }
        each_named(node, &mut |local| {
            named[local.0] = Some((named[local.0].map_or(place, |(first, _)| first), place));
        });
    });

    let is_inside = |local: usize| ends[local].zip(named[local]).is_some_and(|(end, (_, last))| last <= end);

    (0..function.locals.len()).map(|local| local >= function.parameters && is_inside(local)).collect()
}

fn joined(first: Option<Span>, second: Option<Span>) -> Option<Span> {
    match (first, second) {
        (Some(first), Some(second)) => Some(first.with(second)),
        (first, second) => first.or(second),
    }
}

/// The local or the field that holds the list that holds the place.
pub(super) fn root(place: &Place) -> &Place {
    match place {
        Place::Element(outer, _) => root(outer),
        place => place,
    }
}

/// Between which numbers the operator's result is, some of which no `int` may hold.
fn between(operator: Binary, first: Span, second: Span) -> Span {
    let of = |ends: [i128; 4]| Span {
        low: ends.into_iter().min().unwrap_or(LOWEST),
        high: ends.into_iter().max().unwrap_or(HIGHEST),
    };
    match operator {
        Binary::Add => Span { low: first.low + second.low, high: first.high + second.high },
        Binary::Subtract => between(Binary::Add, first, second.turned()),
        Binary::Multiply => {
            of([first.low * second.low, first.low * second.high, first.high * second.low, first.high * second.high])
        }
        Binary::Divide => {
            let reach = first.reach();
            let least = if second.low > 0 { second.low } else { 1 };
            if first.low >= 0 && second.low >= 0 {
                Span { low: 0, high: first.high / least }
            } else {
                Span { low: -reach, high: reach }
            }
        }
        // What is left has the sign of the first, and is nearer to 0 than either.
        Binary::Remainder => {
            let most = (second.reach() - 1).max(0);

            Span { low: if first.low >= 0 { 0 } else { first.low.max(-most) }, high: first.high.clamp(0, most) }
        }
        Binary::BitwiseAnd if first.low >= 0 && second.low >= 0 => Span { low: 0, high: first.high.min(second.high) },
        Binary::BitwiseAnd if first.low >= 0 => Span { low: 0, high: first.high },
        Binary::BitwiseAnd if second.low >= 0 => Span { low: 0, high: second.high },
        Binary::BitwiseOr | Binary::BitwiseXor if first.low >= 0 && second.low >= 0 => {
            let most = first.high.max(second.high).cast_unsigned();

            Span { low: 0, high: ((most + 1).next_power_of_two() - 1).cast_signed() }
        }
        Binary::ShiftRight => Span { low: first.low.min(0), high: first.high.max(0) },
        Binary::ShiftLeft if second.low == second.high && (0..63).contains(&second.low) => {
            let shifted = Span { low: first.low << second.low, high: first.high << second.low };
            if shifted.fits() { shifted } else { WHOLE }
        }
        Binary::Compare => Span { low: -1, high: 1 },
        _ => WHOLE,
    }
}
