//! Which whole numbers the program's `int`s can be, and so which of its operators never overflow.
//!
//! An `int` operator throws where no `int` holds its result, which takes a check beside each. A program is compiled
//! whole, so the compiler sees every value that a local, a parameter, a field or a function's result is given. From
//! those it works out between which two numbers each of them always lies. A list's length, what a remainder leaves and
//! a loop's own number stay far from the ends of an `int`, and a sum of them needs no check.
//!
//! A number that only ever goes up or down by a few takes more steps to pass [`COUNTED`] than any program runs for.

use mago_hash::HashMap;
use mago_hash::HashSet;

use super::borrow::Node;
use super::borrow::each;
use super::borrow::each_in;
use super::borrow::each_statement;
use super::borrow::each_written;
use super::borrow::without_site;
use super::families;
use super::letters;
use super::turns::leaves;
use super::unused::finds_by_name;
use crate::mir::Binary;
use crate::mir::CaseValue;
use crate::mir::Expression;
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

const LOWEST: i128 = i64::MIN as i128;
const HIGHEST: i128 = i64::MAX as i128;
/// How far from 0 a number that goes by a few at a time gets. At a step of 256 and a thousand million steps a second,
/// it takes days to get there, and a year to pass the ends of an `int`.
const COUNTED: i128 = 1 << 56;
/// The most such a step goes by.
const FEW: i128 = 256;
/// More elements than any list, table or text has.
const LENGTHS: i128 = 1 << 47;
/// How often a bound moves by what it is given, before it goes on to the next of [`STOPS`].
const MOVES: u8 = 3;
const STOPS: [i128; 5] = [0, 1 << 31, LENGTHS, COUNTED, HIGHEST];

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

    fn is_few(self) -> bool {
        self.reach() <= FEW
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
    /// Adds what a write gives, and says whether that is new.
    fn takes(&mut self, given: Span) -> bool {
        let Some(span) = self.span else {
            self.span = Some(given);

            return true;
        };
        let mut next = span.with(given);
        if next == span {
            return false;
        }
        if next.high > span.high {
            self.rises = self.rises.saturating_add(1);
            if self.rises > MOVES {
                next.high = STOPS.into_iter().find(|stop| *stop >= next.high).unwrap_or(HIGHEST);
            }
        }
        if next.low < span.low {
            self.falls = self.falls.saturating_add(1);
            if self.falls > MOVES {
                next.low = STOPS.into_iter().map(|stop| -stop).find(|stop| *stop <= next.low).unwrap_or(LOWEST);
            }
        }
        self.span = Some(next);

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

    /// Between which numbers the field of the family always is, where that is less than any `int`.
    pub(super) fn field(&self, family: usize, field: usize) -> Option<Span> {
        self.fields.get(&(family, field)).copied()
    }
}

struct Finds<'program> {
    program: &'program Program,
    families: Vec<usize>,
    locals: Vec<Vec<Cell>>,
    results: Vec<Cell>,
    fields: HashMap<(usize, usize), Cell>,
    /// What the conditions of the loops around the code say of the locals those only change in their step.
    held: Vec<(Local, Span)>,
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

const fn is_number(kind: Type) -> bool {
    matches!(kind, Type::Int | Type::MaybeInt)
}

impl<'program> Finds<'program> {
    fn of(program: &'program Program) -> Self {
        let families = families(&program.classes);
        let mut fields: HashMap<(usize, usize), Cell> = HashMap::default();
        for (class, family) in program.classes.iter().zip(&families) {
            for (field, _) in class.fields.iter().enumerate().filter(|(_, kind)| is_number(**kind)) {
                fields.entry((*family, field)).or_default().takes(Span::one(0));
            }
            for values in &class.cases {
                for (field, value) in values.iter().enumerate() {
                    if let CaseValue::Int(number) = value {
                        fields.entry((*family, field)).or_default().takes(Span::one(*number));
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
            held: Vec::new(),
            at: 0,
            changed: false,
            marks: None,
        };
        let open = found.called_from_elsewhere();
        for (id, function) in program.functions.iter().enumerate() {
            for (local, kind) in function.locals.iter().enumerate().filter(|(_, kind)| is_number(**kind)) {
                let first = if local >= function.parameters {
                    // A local holds 0 before its first write.
                    if *kind == Type::Int { Some(Span::one(0)) } else { None }
                } else if open[id] {
                    Some(WHOLE)
                } else {
                    None
                };
                if let Some(first) = first {
                    found.locals[id][local].takes(first);
                }
            }
        }

        found
    }

    /// The functions that other code than a call the source writes may run, with any values.
    fn called_from_elsewhere(&self) -> Vec<bool> {
        let program = self.program;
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

    fn function(&mut self, id: usize) {
        self.at = id;
        self.statements(&self.program.functions[id].body);
    }

    fn statements(&mut self, statements: &'program [Statement]) {
        let outside = self.held.len();
        for (at, statement) in statements.iter().enumerate() {
            match statement {
                Statement::If { condition, then, otherwise } => {
                    self.expression(condition);
                    let around = self.held.len();
                    for (body, holds) in [(then, true), (otherwise, false)] {
                        self.holds(condition, holds, body);
                        self.statements(body);
                        self.held.truncate(around);
                    }
                    // What runs after a branch that leaves is what the other one leads to.
                    let rest = &statements[at + 1..];
                    if then.last().is_some_and(leaves) {
                        self.holds(condition, false, rest);
                    } else if otherwise.last().is_some_and(leaves) {
                        self.holds(condition, true, rest);
                    }
                }
                Statement::Loop { condition, body, step, test_first } => {
                    self.expression(condition);
                    let around = self.held.len();
                    if *test_first {
                        self.holds(condition, true, body);
                    }
                    self.statements(body);
                    self.step(step);
                    self.held.truncate(around);
                }
                Statement::Try { body, catches, finally } => {
                    self.node(Node::Statement(statement));
                    self.statements(body);
                    for catch in catches {
                        self.statements(&catch.body);
                    }
                    self.statements(finally);
                }
                statement => {
                    let mut nodes = Vec::new();
                    each_statement(statement, &mut |node| nodes.push(node));
                    for node in nodes {
                        self.node(node);
                    }
                }
            }
        }
        self.held.truncate(outside);
    }

    /// Keeps what it says of each local that neither the condition nor the body writes that the condition is true, or
    /// that it is not.
    fn holds(&mut self, condition: &'program Expression, is_true: bool, body: &'program [Statement]) {
        let mut written = Vec::new();
        let mut found = |node: Node<'_>| each_written(node, &mut |local| written.push(local));
        each(condition, &mut |node| found(node));
        each_in(body, &mut |node| found(node));
        self.says(condition, is_true, &written);
    }

    fn says(&mut self, condition: &Expression, is_true: bool, written: &[Local]) {
        let (operator, left, right) = match without_site(condition) {
            Expression::Binary(operator, Type::Int, left, right) => (*operator, left, right),
            Expression::And(first, second) if is_true => {
                self.says(first, true, written);
                return self.says(second, true, written);
            }
            Expression::Or(first, second) if !is_true => {
                self.says(first, false, written);
                return self.says(second, false, written);
            }
            Expression::Unary(Unary::Not, condition) => return self.says(condition, !is_true, written),
            _ => return,
        };
        let operator = match (operator, is_true) {
            (Binary::Less, false) => Binary::GreaterOrEqual,
            (Binary::LessOrEqual, false) => Binary::Greater,
            (Binary::Greater, false) => Binary::LessOrEqual,
            (Binary::GreaterOrEqual, false) => Binary::Less,
            (Binary::NotEqual, false) => Binary::Equal,
            (Binary::Equal, false) => return,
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
            let Expression::Local(local) = without_site(side) else {
                continue;
            };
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
            if !written.contains(local) {
                self.held.push((*local, held));
            }
        }
    }

    /// Reads a loop's step. A local it writes once still holds there what the condition said of it, and nothing after.
    fn step(&mut self, step: &'program [Statement]) {
        for statement in step {
            self.statements(std::slice::from_ref(statement));
            let mut written = Vec::new();
            each_statement(statement, &mut |node| each_written(node, &mut |local| written.push(local)));
            self.held.retain(|(local, _)| !written.contains(local));
        }
    }

    fn expression(&mut self, expression: &'program Expression) {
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
                if self.program.functions[self.at].returns.is_some_and(is_number)
                    && let Some(given) = self.span(value)
                {
                    self.changed |= self.results[self.at].takes(given);
                }
            }
            node => {
                if let Node::Expression(Expression::TypedJson(_, plan, _)) = node {
                    for planned in &plan.classes {
                        let family = self.families[planned.class.0];
                        for field in 0..self.program.classes[planned.class.0].fields.len() {
                            if let Some(cell) = self.fields.get_mut(&(family, field)) {
                                self.changed |= cell.takes(WHOLE);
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
                    && let Place::Field(_, class, field) = place.as_ref()
                    && let Some(cell) = self.fields.get_mut(&(self.families[class.0], *field))
                {
                    self.changed |= cell.takes(WHOLE);
                }
                let mut written = Vec::new();
                each_written(node, &mut |local| written.push(local));
                for local in written {
                    self.give(local, Some(WHOLE));
                }
            }
        }
    }

    fn write(&mut self, local: Local, value: &'program Expression) {
        if self.kind(local).is_some_and(is_number) {
            let given = self.span(value);
            self.give(local, given);
        }
    }

    fn give(&mut self, local: Local, given: Option<Span>) {
        if self.kind(local).is_some_and(is_number)
            && let Some(given) = given
        {
            self.changed |= self.locals[self.at][local.0].takes(given);
        }
    }

    fn write_field(&mut self, class: usize, field: usize, value: &'program Expression) {
        if !self.program.classes[class].fields.get(field).copied().is_some_and(is_number) {
            return;
        }
        if let Some(given) = self.span(value) {
            self.changed |= self.fields.entry((self.families[class], field)).or_default().takes(given);
        }
    }

    /// Gives the values to the function's parameters from `first` on, then `last`.
    fn pass(&mut self, function: usize, first: usize, values: &'program [Expression], last: Option<Option<Span>>) {
        let called = &self.program.functions[function];
        let given: Vec<Option<Span>> = values.iter().map(|value| self.span(value)).chain(last).collect();
        for parameter in first..called.parameters {
            if is_number(called.locals[parameter]) {
                let given = given.get(parameter - first).copied().unwrap_or(Some(WHOLE));
                if let Some(given) = given {
                    self.changed |= self.locals[function][parameter].takes(given);
                }
            }
        }
    }

    fn kind(&self, local: Local) -> Option<Type> {
        self.program.functions[self.at].locals.get(local.0).copied()
    }

    /// Which numbers the expression can give, or none where it gives none.
    fn span(&self, expression: &Expression) -> Option<Span> {
        Some(match expression {
            Expression::Int(number) => Span::one(*number),
            Expression::Local(local) | Expression::Replace(local, _) => {
                if !self.kind(*local).is_some_and(is_number) {
                    return Some(WHOLE);
                }
                let span = self.locals[self.at][local.0].span?;
                self.held.iter().filter(|(held, _)| held == local).fold(span, |span, (_, held)| Span {
                    low: span.low.max(held.low).min(span.high),
                    high: span.high.min(held.high).max(span.low),
                })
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
            Expression::Count(_) | Expression::Size(_) | Expression::ArrayCount(_) | Expression::TextLength(_) => {
                LENGTH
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
            Expression::Conditional(_, first, second) => match (self.span(first), self.span(second)) {
                (Some(first), Some(second)) => first.with(second),
                (first, second) => return first.or(second),
            },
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

    /// Keeps what is known of the operator, once every span is found.
    fn mark(&mut self, expression: &'program Expression) {
        if self.marks.is_none() {
            return;
        }
        let (exact, natural) = match expression {
            Expression::Unary(Unary::NegateInt, value) => {
                (self.span(value).is_some_and(|value| value.low > LOWEST), None)
            }
            Expression::Binary(operator, Type::Int, first, second) => {
                let (Some(first), Some(second)) = (self.span(first), self.span(second)) else {
                    return;
                };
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

/// Between which numbers the operator's result is, some of which no `int` may hold.
fn between(operator: Binary, first: Span, second: Span) -> Span {
    let of = |ends: [i128; 4]| Span {
        low: ends.into_iter().min().unwrap_or(LOWEST),
        high: ends.into_iter().max().unwrap_or(HIGHEST),
    };
    match operator {
        Binary::Add => counted(first, second),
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

/// The sum of a number that counts and a few, which stays where such a number stays.
fn counted(first: Span, second: Span) -> Span {
    let sum = Span { low: first.low + second.low, high: first.high + second.high };
    let counts = if second.is_few() {
        first
    } else if first.is_few() {
        second
    } else {
        return sum;
    };

    Span {
        low: if counts.low >= -COUNTED { sum.low.max(-COUNTED) } else { sum.low },
        high: if counts.high <= COUNTED { sum.high.min(COUNTED) } else { sum.high },
    }
}
