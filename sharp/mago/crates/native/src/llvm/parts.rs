//! Finds the locals that hold a part of another text only for code that reads its bytes, so the part needs no memory.
//!
//! `const frame = text.substring(at, at + 4);` makes a text each time, though the bytes of `text` already say it. Where
//! nothing keeps `frame`, and `text` stays as it is until the last read of it, the local holds a text that lies in the
//! function's own room and names those bytes, as Rust's `&str`. A table that takes it for a key keeps a copy.

use mago_hash::HashMap;

use super::borrow::Lender;
use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::each_named;
use super::borrow::each_statement;
use super::borrow::each_written;
use super::borrow::without_site;
use super::letters;
use super::measured;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;

/// The functions of sharp/runtime that only read the texts they are given, beside those of [`super::READS_BYTES`]. A
/// text they give is none of those, nor names the bytes of one.
const READS: [&str; 14] = [
    letters::BYTE,
    letters::FIRST_POINT,
    letters::NEXT,
    measured::LENGTH,
    "sharp_mb_ltrim",
    "sharp_mb_rtrim",
    "sharp_mb_strtolower",
    "sharp_mb_strtoupper",
    "sharp_mb_substr",
    "sharp_mb_trim",
    "sharp_text_characters_from",
    "sharp_text_kept",
    "sharp_text_next_line",
    "sharp_text_next_part",
];

/// The functions that give one part of a text after another, and the one of each that lays it in the function's room.
/// The first takes the part before it last, whose memory can go to the next.
pub(super) const NEXT: [(&str, &str); 2] =
    [("sharp_text_next_part", "sharp_text_next_part_cut"), ("sharp_text_next_line", "sharp_text_next_line_cut")];

/// The text that a value is a part of.
fn part_of<'body>(value: &'body Expression, program: &Program) -> Option<&'body Expression> {
    match without_site(value) {
        Expression::Call(called, values) if letters::is_substring(&program.functions[called.0]) => values.first(),
        Expression::Mutate(symbol, _, values, _) if NEXT.iter().any(|(next, _)| next == symbol) => values.first(),
        _ => None,
    }
}

/// Which parameters of each function hold a text that the function only reads.
pub(super) struct Reads(Vec<Vec<bool>>);

impl Reads {
    pub(super) fn of(program: &Program) -> Self {
        let texts = |function: &Function| {
            function.locals[..function.parameters].iter().map(|kind| *kind == Type::Text).collect::<Vec<_>>()
        };
        let mut reads = Self(program.functions.iter().map(texts).collect());
        loop {
            let mut changed = false;
            for (id, function) in program.functions.iter().enumerate() {
                if !reads.0[id].contains(&true) {
                    continue;
                }
                let mut named = Named { parameters: function.parameters, ..Named::default() };
                each_in(&function.body, &mut |node| named.node(node, &reads));
                for local in 0..function.parameters {
                    if reads.0[id][local] && !named.reads_only(Local(local)) {
                        reads.0[id][local] = false;
                        changed = true;
                    }
                }
            }
            if !changed {
                return reads;
            }
        }
    }

    /// The locals of the function that hold a part of a text for such code.
    pub(super) fn parts(&self, program: &Program, id: usize, lender: &Lender<'_>) -> Vec<Local> {
        let function = &program.functions[id];
        if lender.jumps() || function.yields.is_some() || function.asynchronous {
            return Vec::new();
        }
        let mut named = Named { parameters: function.parameters, ..Named::default() };
        each_in(&function.body, &mut |node| named.node(node, self));
        let mut found: Vec<(Local, Local)> = Vec::new();
        let mut lists: Vec<&[Statement]> = vec![&function.body];
        while let Some(list) = lists.pop() {
            for (at, statement) in list.iter().enumerate() {
                if let Statement::Set(local, value) = statement
                    && local.0 >= function.parameters
                    && let Some(Expression::Local(of)) = part_of(value, program).map(without_site)
                    && named.reads_only(*local)
                    && (!lender.local(*of) || (of.0 < function.parameters && lender.is_fixed(*of)))
                    && !lender.local(*local)
                    && stays_until_read(&list[at..], *local, *of, named.count(*local))
                {
                    found.push((*local, *of));
                }
                inside(statement, &mut lists);
            }
        }
        // The bytes of a part of a part are the first text's, which this does not follow.
        let all: Vec<Local> = found.iter().map(|(local, _)| *local).collect();
        found.retain(|(_, of)| !all.contains(of));

        found.into_iter().map(|(local, _)| local).collect()
    }
}

/// The lists of statements that the statement runs.
fn inside<'body>(statement: &'body Statement, lists: &mut Vec<&'body [Statement]>) {
    match statement {
        Statement::If { then, otherwise, .. } => lists.extend([then.as_slice(), otherwise]),
        Statement::Loop { body, .. } => lists.push(body),
        Statement::Try { body, catches, finally } => {
            lists.extend([body.as_slice(), finally]);
            lists.extend(catches.iter().map(|catch| catch.body.as_slice()));
        }
        _ => {}
    }
}

/// Whether each of the `count` places that name the local is among the statements, the first of which sets it from the
/// text `of`, and none of those up to the last one writes that text or lets it go.
fn stays_until_read(statements: &[Statement], local: Local, of: Local, count: usize) -> bool {
    let (mut found, mut last) = (0, 0);
    for (at, statement) in statements.iter().enumerate() {
        let before = found;
        each_statement(statement, &mut |node| {
            if !matches!(node, Node::Statement(Statement::End(_))) {
                each_named(node, &mut |named| found += usize::from(named == local));
            }
        });
        // The part before may be named where the next one is cut.
        if at == 0 && !(1..=2).contains(&found) {
            return false;
        }
        if found > before {
            last = at;
        }
    }
    let mut stays = found == count;
    for statement in &statements[..=last] {
        each_statement(statement, &mut |node| {
            each_written(node, &mut |written| stays &= written != of);
            stays &= !matches!(node, Node::Statement(Statement::End(ended)) if *ended == of);
        });
    }

    stays
}

/// How often a body names each local, and how often for code that only reads the bytes of its text.
#[derive(Default)]
struct Named {
    parameters: usize,
    all: HashMap<Local, usize>,
    read: HashMap<Local, usize>,
}

impl Named {
    fn count(&self, local: Local) -> usize {
        self.all.get(&local).copied().unwrap_or_default()
    }

    fn reads_only(&self, local: Local) -> bool {
        self.count(local) == self.read.get(&local).copied().unwrap_or_default()
    }

    fn node(&mut self, node: Node<'_>, reads: &Reads) {
        match node {
            Node::Statement(Statement::End(_)) => return,
            // One write, of the part itself.
            Node::Statement(Statement::Set(local, value))
                if local.0 >= self.parameters
                    && matches!(without_site(value), Expression::Call(..) | Expression::Mutate(..)) =>
            {
                *self.read.entry(*local).or_default() += 1;
            }
            Node::Expression(expression) => match expression {
                Expression::Binary(_, Type::Text, one, two) => self.reads([&**one, &**two]),
                Expression::TextLength(text) => self.reads([&**text]),
                Expression::Lookup(_, key, Type::Text, _) | Expression::Has(_, key, Type::Text) => self.reads([&**key]),
                Expression::Put(_, key, _, Type::Text) => self.reads([&**key]),
                Expression::Runtime(symbol, _, values) | Expression::Mutate(symbol, _, values, _)
                    if READS.contains(symbol) || super::READS_BYTES.contains(symbol) =>
                {
                    self.reads(values);
                }
                Expression::Call(called, values) => {
                    let known = values.iter().zip(&reads.0[called.0]).filter(|(_, reads)| **reads);
                    self.reads(known.map(|(value, _)| value));
                }
                _ => {}
            },
            _ => {}
        }
        each_named(node, &mut |local| *self.all.entry(local).or_default() += 1);
    }

    fn reads<'body>(&mut self, values: impl IntoIterator<Item = &'body Expression>) {
        for value in values {
            if let Expression::Local(local) = without_site(value) {
                *self.read.entry(*local).or_default() += 1;
            }
        }
    }
}
