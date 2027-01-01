//! Reads `line.split(",")[2]` where it stands in the line, where the code only counts the pieces of a text and reads some
//! of them by a number the source writes.
//!
//! `split` makes a list and a text for each piece, and most code that reads a line of a file asks for two or three of
//! them. So a local that holds such a list holds the text itself, and where its first pieces end. A piece the text does
//! not have is read from the list after all, which throws as it would have.

use mago_hash::HashMap;

use crate::fuse::pieces::End;
use crate::fuse::pieces::cut;
use crate::llvm::borrow::changed_by;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::take::bare;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::blocks;
use crate::walk::children;
use crate::walk::each_child;
use crate::walk::each_in;
use crate::walk::parts;

/// The last piece whose end is looked for as soon as the text is there.
const LAST: i64 = 63;

pub(crate) fn read(program: &mut Program) {
    let mut functions = std::mem::take(&mut program.functions);
    for at in 0..functions.len() {
        let mut named = HashMap::default();
        let mut splits = false;
        each_in(&functions[at].body, &mut |node| {
            let Node::Expression(expression) = node else {
                return;
            };
            if let Expression::Local(local) = expression {
                *named.entry(*local).or_default() += 1;
            }
            splits |= matches!(expression, Expression::Call(called, arguments)
                if matches!(cut(&functions[called.0], arguments), Some(End::Delimiter(_))));
        });
        if !splits {
            continue;
        }
        let mut function = functions[at].clone();
        let delimiter = |value: &Expression| match bare(value) {
            Expression::Call(called, arguments) => match cut(&functions[called.0], arguments) {
                Some(End::Delimiter(delimiter)) => Some(delimiter),
                _ => None,
            },
            _ => None,
        };
        let mut cells = Cells { delimiter: &delimiter, locals: &mut function.locals, named: &named };
        for statement in &mut function.body {
            parts(statement, &mut |child| cells.at_once(child));
        }
        cells.block(&mut function.body);
        functions[at] = function;
    }
    program.functions = functions;
}

/// What is read of the list of a local.
#[derive(Default)]
struct Reads {
    all: usize,
    plain: usize,
    counts: bool,
    last: Option<i64>,
}

/// A text, and where its pieces end, in place of the list of them.
struct Pieces {
    list: Local,
    text: Local,
    delimiter: Vec<u8>,
    /// The call that makes the list of the text.
    split: Expression,
    count: Option<Local>,
    ends: Vec<Local>,
}

struct Cells<'program> {
    /// What the expression cuts a text at, where it makes a list of all its pieces.
    delimiter: &'program dyn Fn(&Expression) -> Option<Vec<u8>>,
    locals: &'program mut Vec<Type>,
    /// How often the function reads each local.
    named: &'program HashMap<Local, usize>,
}

impl Cells<'_> {
    fn block(&mut self, statements: &mut Vec<Statement>) {
        let mut at = 0;
        while at < statements.len() {
            if let Some((sets, pieces)) = self.pieces(statements, at) {
                for statement in &mut statements[at + 1..] {
                    parts(statement, &mut |child| pieces.child(child));
                }
                let count = sets.len();
                statements.splice(at..=at, sets);
                at += count;
                continue;
            }
            blocks(&mut statements[at], &mut |statements| self.block(statements));
            at += 1;
        }
    }

    /// What takes the place of the statement that gives a local a list of pieces, where the statements after it are the
    /// only ones that read the list.
    fn pieces(&mut self, statements: &[Statement], at: usize) -> Option<(Vec<Statement>, Pieces)> {
        let Statement::Set(list, value) = &statements[at] else {
            return None;
        };
        let delimiter = (self.delimiter)(value)?;
        let reads = reads(&statements[at + 1..], *list)?;
        if reads.all != reads.plain || Some(&reads.all) != self.named.get(list) {
            return None;
        }

        self.cut(value, delimiter, *list, &reads)
    }

    /// What gives the locals of the pieces that are read what they hold, where the value is the list of all pieces.
    fn cut(
        &mut self,
        value: &Expression,
        delimiter: Vec<u8>,
        list: Local,
        reads: &Reads,
    ) -> Option<(Vec<Statement>, Pieces)> {
        let mut split = bare(value).clone();
        let Expression::Call(_, arguments) = &mut split else {
            return None;
        };
        let text = self.local(Type::Text);
        let given = std::mem::replace(&mut arguments[0], Expression::Local(text));
        let cut = Expression::Text(delimiter.clone());
        let mut sets = vec![Statement::Set(text, given)];
        let count = reads.counts.then(|| {
            let count = self.local(Type::Int);
            let taken = vec![Expression::Local(text), cut.clone()];
            sets.push(Statement::Set(count, Expression::Runtime("sharp_text_pieces", Type::Int, taken)));

            count
        });
        let mut ends = Vec::new();
        for _ in 0..reads.last.map_or(0, |last| last + 1) {
            let end = self.local(Type::Int);
            let (symbol, from) = match ends.last() {
                Some(before) => ("sharp_text_piece_end", Expression::Local(*before)),
                None => ("sharp_text_until", Expression::Int(0)),
            };
            let taken = vec![Expression::Local(text), cut.clone(), from];
            sets.push(Statement::Set(end, Expression::Runtime(symbol, Type::Int, taken)));
            ends.push(end);
        }

        Some((sets, Pieces { list, text, delimiter, split, count, ends }))
    }

    /// Reads one piece of a list that no local holds.
    fn at_once(&mut self, child: Child<'_>) {
        match child {
            Child::Expression(expression) => {
                children(expression, &mut |child| self.at_once(child));
                let Expression::Index(list, place, _) = expression else {
                    return;
                };
                let Some(delimiter) = (self.delimiter)(list) else {
                    return;
                };
                let Expression::Int(place @ 0..=LAST) = *bare(place) else {
                    return;
                };
                let reads = Reads { last: Some(place), ..Reads::default() };
                let Some((sets, pieces)) = self.cut(list, delimiter, Local(usize::MAX), &reads) else {
                    return;
                };
                let first = pieces.piece(place as usize);
                *expression = sets.into_iter().rev().fold(first, |then, set| match set {
                    Statement::Set(local, value) => {
                        Expression::Then(Box::new(Expression::Assign(local, Box::new(value))), Box::new(then))
                    }
                    _ => then,
                });
            }
            Child::Statement(statement) => parts(statement, &mut |child| self.at_once(child)),
            Child::Statements(statements) => {
                for statement in statements {
                    parts(statement, &mut |child| self.at_once(child));
                }
            }
            Child::Place(place) => each_child(Child::Place(place), &mut |expression| {
                self.at_once(Child::Expression(expression));
            }),
        }
    }

    fn local(&mut self, kind: Type) -> Local {
        self.locals.push(kind);

        Local(self.locals.len() - 1)
    }
}

/// What the statements read of the list of the local, where they leave it as it is.
fn reads(statements: &[Statement], list: Local) -> Option<Reads> {
    let (mut reads, mut changes) = (Reads::default(), false);
    each_in(statements, &mut |node| {
        changed_by(node, &mut |changed| changes |= changed == list);
        let Node::Expression(expression) = node else {
            return;
        };
        match expression {
            Expression::Local(local) | Expression::Valid(local) | Expression::Current(local, _) => {
                reads.all += usize::from(*local == list);
            }
            Expression::Count(held) if holds(held, list) => {
                reads.plain += 1;
                reads.counts = true;
            }
            Expression::Index(held, place, _) if holds(held, list) => {
                if let Expression::Int(place @ 0..=LAST) = bare(place) {
                    reads.plain += 1;
                    reads.last = reads.last.max(Some(*place));
                }
            }
            _ => {}
        }
    });

    (!changes).then_some(reads)
}

fn holds(expression: &Expression, local: Local) -> bool {
    *bare(expression) == Expression::Local(local)
}

impl Pieces {
    fn child(&self, child: Child<'_>) {
        match child {
            Child::Expression(expression) => {
                match expression {
                    Expression::Count(held) if holds(held, self.list) => {
                        if let Some(count) = self.count {
                            *expression = Expression::Local(count);
                        }
                        return;
                    }
                    Expression::Index(held, place, _) if holds(held, self.list) => {
                        if let Expression::Int(place) = bare(place) {
                            *expression = self.piece(*place as usize);
                        }
                        return;
                    }
                    _ => {}
                }
                children(expression, &mut |child| self.child(child));
            }
            Child::Statement(statement) => parts(statement, &mut |child| self.child(child)),
            Child::Statements(statements) => {
                for statement in statements {
                    parts(statement, &mut |child| self.child(child));
                }
            }
            Child::Place(place) => each_child(Child::Place(place), &mut |expression| {
                self.child(Child::Expression(expression));
            }),
        }
    }

    fn piece(&self, place: usize) -> Expression {
        let (text, end) = (Expression::Local(self.text), Expression::Local(self.ends[place]));
        let start = place.checked_sub(1).map_or(Expression::Int(0), |before| {
            let [end, length] =
                [Expression::Local(self.ends[before]), Expression::Int(self.delimiter.len() as i64)].map(Box::new);

            Expression::Binary(Binary::Add, Type::Int, end, length)
        });
        let has = Expression::Runtime("sharp_text_has_piece", Type::Bool, vec![text.clone(), end.clone()]);
        let list = Box::new(self.split.clone());

        Expression::Conditional(
            Box::new(has),
            Box::new(Expression::Runtime("sharp_text_part", Type::Text, vec![text, start, end])),
            Box::new(Expression::Index(list, Box::new(Expression::Int(place as i64)), Type::Text)),
        )
    }
}
