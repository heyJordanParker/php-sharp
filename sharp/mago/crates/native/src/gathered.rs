//! Joins the texts of a list as they are added to it, where the code only adds to the list and joins it.
//!
//! `lines.add(line)` in a loop and `lines.join("\n")` after it is how code puts a long text together. The list holds a
//! text for each line until then, so a local that holds such a list holds the joined text itself, and each text is
//! written once, where it ends up.

use mago_hash::HashMap;
use mago_hash::HashSet;

use crate::fuse::is_join;
use crate::llvm::borrow::changed_by;
use crate::mir::Binary;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::take::bare;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::blocks;
use crate::walk::children;
use crate::walk::each;
use crate::walk::each_child;
use crate::walk::each_in;
use crate::walk::parts;

pub(crate) fn join(program: &mut Program) {
    let joins: Vec<bool> = program.functions.iter().map(is_join).collect();
    for function in &mut program.functions {
        let mut gathered = gathered(&mut function.body, &joins);
        // The caller makes the list of a parameter.
        gathered.retain(|(list, _)| list.0 >= function.parameters);
        if gathered.is_empty() {
            continue;
        }
        let mut local = |kind| {
            function.locals.push(kind);

            Local(function.locals.len() - 1)
        };
        let texts = gathered
            .into_iter()
            .map(|(list, separator)| (list, Joined { text: local(Type::Text), count: local(Type::Int), separator }))
            .collect();
        let gathering = Gathering { texts, joins: &joins };
        for statement in &mut function.body {
            parts(statement, &mut |child| gathering.child(child));
        }
        gathering.block(&mut function.body);
    }
}

/// What the code does with the list of a local.
#[derive(Default)]
struct Uses {
    /// How often the local is named, and how often where the joined text can take the list's place.
    all: usize,
    plain: usize,
    changes: usize,
    plain_changes: usize,
    separators: HashSet<Vec<u8>>,
}

/// The text that takes the place of a list, and how many texts are in it.
struct Joined {
    text: Local,
    count: Local,
    separator: Vec<u8>,
}

struct Gathering<'program> {
    texts: HashMap<Local, Joined>,
    /// Whether each function is the library's `join`.
    joins: &'program [bool],
}

/// The locals that hold a list which is only added to, counted, and joined with one text.
fn gathered(body: &mut Vec<Statement>, joins: &[bool]) -> Vec<(Local, Vec<u8>)> {
    let mut all: HashMap<Local, Uses> = HashMap::default();
    each_in(body, &mut |node| {
        changed_by(node, &mut |local| all.entry(local).or_default().changes += 1);
        match node {
            Node::Expression(Expression::Local(local) | Expression::Valid(local) | Expression::Current(local, _)) => {
                all.entry(*local).or_default().all += 1;
            }
            Node::Expression(expression) => {
                if let Some(list) = counted(expression) {
                    all.entry(list).or_default().plain += 1;
                }
                if let Some((list, separator)) = joined(expression, joins) {
                    let uses = all.entry(list).or_default();
                    uses.plain += 1;
                    uses.separators.insert(separator.to_vec());
                }
            }
            _ => {}
        }
    });
    each_block(body, &mut |statement| match statement {
        Statement::Set(local, value) if is_list(value) => all.entry(*local).or_default().plain_changes += 1,
        Statement::Append(Place::Local(list), value) if !names(value, *list) => {
            all.entry(*list).or_default().plain_changes += 1;
        }
        _ => {}
    });
    let mut found: Vec<_> = all
        .into_iter()
        .filter(|(_, uses)| uses.all == uses.plain && uses.changes == uses.plain_changes && uses.separators.len() == 1)
        .filter_map(|(list, uses)| Some((list, uses.separators.into_iter().next()?)))
        .collect();
    found.sort_unstable_by_key(|(list, _)| list.0);

    found
}

/// Calls `found` on each statement that stands among others in a block, and in none of an expression.
fn each_block(statements: &mut Vec<Statement>, found: &mut dyn FnMut(&Statement)) {
    for statement in statements {
        found(statement);
        blocks(statement, &mut |statements| each_block(statements, found));
    }
}

/// Whether the value is a list the source writes, whose texts are all there.
fn is_list(value: &Expression) -> bool {
    matches!(bare(value), Expression::List(Element::Counted, _))
}

fn names(value: &Expression, list: Local) -> bool {
    let mut names = false;
    each(value, &mut |node| {
        names |= matches!(node, Node::Expression(Expression::Local(local)) if *local == list);
    });

    names
}

fn counted(expression: &Expression) -> Option<Local> {
    match expression {
        Expression::Count(list) => local_of(list),
        _ => None,
    }
}

/// The list the expression joins, and the text it puts between each two.
fn joined<'body>(expression: &'body Expression, joins: &[bool]) -> Option<(Local, &'body [u8])> {
    let Expression::Call(called, arguments) = expression else {
        return None;
    };
    let [list, separator] = arguments.as_slice() else {
        return None;
    };
    let Expression::Text(separator) = bare(separator) else {
        return None;
    };

    joins[called.0].then_some((local_of(list)?, separator))
}

fn local_of(expression: &Expression) -> Option<Local> {
    match bare(expression) {
        Expression::Local(local) => Some(*local),
        _ => None,
    }
}

impl Gathering<'_> {
    fn block(&self, statements: &mut Vec<Statement>) {
        let before = std::mem::take(statements);
        for statement in before {
            match statement {
                Statement::Set(list, value) if let Some(joined) = self.texts.get(&list) => {
                    statements.extend(joined.started(value));
                }
                Statement::Append(Place::Local(list), value) if let Some(joined) = self.texts.get(&list) => {
                    statements.extend(joined.added(value));
                }
                mut statement => {
                    blocks(&mut statement, &mut |statements| self.block(statements));
                    statements.push(statement);
                }
            }
        }
    }

    fn child(&self, child: Child<'_>) {
        each_child(child, &mut |expression| {
            let of = |list| self.texts.get(&list);
            if let Some(joined) = counted(expression).and_then(of) {
                *expression = Expression::Local(joined.count);
            } else if let Some(joined) = joined(expression, self.joins).and_then(|(list, _)| of(list)) {
                *expression = Expression::Local(joined.text);
            } else {
                children(expression, &mut |child| self.child(child));
            }
        });
    }
}

impl Joined {
    /// What takes the place of giving the local a list the source writes.
    fn started(&self, list: Expression) -> Vec<Statement> {
        let mut list = list;
        while let Expression::At(_, inner) = list {
            list = *inner;
        }
        let Expression::List(_, texts) = list else {
            return Vec::new();
        };
        let count = Expression::Int(texts.len() as i64);
        let mut all = Vec::new();
        for text in texts {
            if !all.is_empty() {
                all.push(Expression::Text(self.separator.clone()));
            }
            all.push(text);
        }
        let text = if all.is_empty() { Expression::Text(Vec::new()) } else { Expression::Join(all) };

        vec![Statement::Set(self.text, text), Statement::Set(self.count, count)]
    }

    /// What takes the place of adding the text to the list.
    fn added(&self, text: Expression) -> Vec<Statement> {
        let [count, zero, one] = [Expression::Local(self.count), Expression::Int(0), Expression::Int(1)].map(Box::new);
        let mut all = vec![Expression::Local(self.text)];
        if !self.separator.is_empty() {
            let is_first = Expression::Binary(Binary::Equal, Type::Int, count.clone(), zero);
            let [none, separator] = [Vec::new(), self.separator.clone()].map(|text| Box::new(Expression::Text(text)));
            all.push(Expression::Conditional(Box::new(is_first), none, separator));
        }
        all.push(text);

        vec![
            Statement::Set(self.text, Expression::Join(all)),
            Statement::Set(self.count, Expression::Binary(Binary::Add, Type::Int, count, one)),
        ]
    }
}
