//! Lays the rows of a table the source writes one after another.
//!
//! `const sides = [[0, 1], [1, 0]]; for (const side of sides) { x += side[0]; }` reads a list for each row and looks at
//! its length before it reads the number. The rows are as long as each other and never change, so one list holds the
//! numbers of all of them, and a row is where its first one lies in it.

use mago_hash::HashMap;
use mago_hash::HashSet;

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::each_named;
use super::borrow::without_site;
use super::fused::in_blocks;
use crate::mir::Binary;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_rows(mut program: Program) -> Program {
    for function in &mut program.functions {
        let found = tables(function);
        if !found.tables.is_empty() {
            lay(function, found);
        }
    }

    program
}

/// A table that only loops over its rows read.
#[derive(Clone, Copy)]
struct Table {
    element: Element,
    rows: i64,
    /// How many elements each row has.
    wide: i64,
}

#[derive(Default)]
struct Found {
    /// The locals that hold each table.
    tables: HashMap<Local, Table>,
    /// Where the source writes each.
    written: HashSet<*const Expression>,
    /// The local that holds the row of a loop's turn, with the table's.
    rows: HashMap<Local, Local>,
}

/// What a function does with a local, as how often each thing stands in it.
#[derive(Clone, Copy, Default)]
struct Uses {
    named: usize,
    /// Those of its uses that the pass knows how to change.
    known: usize,
    sets: usize,
}

fn tables(function: &Function) -> Found {
    let mut found = Found::default();
    each_in(&function.body, &mut |node| {
        if let Node::Statement(Statement::Set(local, value)) = node
            && let Some(table) = written(value)
        {
            found.tables.insert(*local, table);
            found.written.insert(std::ptr::from_ref(value));
        }
    });
    if found.tables.is_empty() {
        return found;
    }
    let mut turns = Vec::new();
    let mut uses = vec![Uses::default(); function.locals.len()];
    each_in(&function.body, &mut |node| {
        if let Node::Statement(Statement::Set(local, value)) = node
            && let Expression::Local(other) = without_site(value)
            && let Some(table) = found.tables.get(other).copied()
        {
            found.tables.insert(*local, table);
        }
        if let Node::Statement(statement) = node
            && let Some(Looped { at, row, list }) = looped(statement)
            && found.tables.contains_key(&list)
        {
            found.rows.insert(row, list);
            turns.push(at);
            uses[list.0].known += 1;
            // The loop asks for it, reads the row there, and moves it.
            uses[at.0].known += 4;
        }
    });
    each_in(&function.body, &mut |node| {
        each_named(node, &mut |local| uses[local.0].named += 1);
        match node {
            Node::Statement(Statement::Set(local, value)) => {
                let is_below = turns.contains(local) && !matches!(without_site(value), Expression::Int(0..));
                uses[local.0].known += usize::from(!is_below);
                uses[local.0].sets += 1;
                if let Expression::Local(other) = without_site(value)
                    && found.tables.contains_key(local)
                {
                    uses[other.0].known += 1;
                }
            }
            Node::Expression(Expression::Count(list)) => {
                if let Expression::Local(list) = without_site(list) {
                    uses[list.0].known += 1;
                }
            }
            Node::Expression(Expression::Index(list, at, _)) => {
                if let (Expression::Local(row), Expression::Int(at)) = (without_site(list), without_site(at))
                    && let Some(table) = found.rows.get(row).and_then(|list| found.tables.get(list))
                    && (0..table.wide).contains(at)
                {
                    uses[row.0].known += 1;
                }
            }
            _ => {}
        }
    });
    let is_known = |local: &Local| {
        let uses = uses[local.0];

        local.0 >= function.parameters && uses.sets == 1 && uses.named == uses.known
    };
    let is_turn = |local: &Local| uses[local.0].named == uses[local.0].known;
    // One that is read in another way keeps all of them as they are, which nearly no function has.
    if !found.tables.keys().chain(found.rows.keys()).all(is_known) || !turns.iter().all(is_turn) {
        return Found::default();
    }

    found
}

/// The table the expression makes, where its rows are of one length.
fn written(value: &Expression) -> Option<Table> {
    let Expression::Fixed(Element::Counted, rows) = without_site(value) else {
        return None;
    };
    let mut table = None;
    for row in rows {
        let Expression::Fixed(element @ (Element::Word | Element::Byte), values) = without_site(row) else {
            return None;
        };
        let wide = values.len() as i64;
        let (_, first) = table.get_or_insert((*element, wide));
        if *first != wide || wide == 0 {
            return None;
        }
    }

    table.map(|(element, wide)| Table { element, rows: rows.len() as i64, wide })
}

/// The locals of a loop over a table.
struct Looped {
    at: Local,
    row: Local,
    list: Local,
}

/// The locals of the loop over the rows of a list that the statement is.
fn looped(statement: &Statement) -> Option<Looped> {
    let Statement::Loop { condition, body, step, test_first: true } = statement else {
        return None;
    };
    let Expression::Binary(Binary::Less, Type::Int, at, count) = without_site(condition) else {
        return None;
    };
    let (Expression::Local(at), Expression::Count(list)) = (without_site(at), without_site(count)) else {
        return None;
    };
    let Expression::Local(list) = without_site(list) else {
        return None;
    };
    let Some(Statement::Set(row, value)) = body.first() else {
        return None;
    };
    let Expression::Index(rows, index, Type::List(_)) = without_site(value) else {
        return None;
    };
    let is_row = *without_site(rows) == Expression::Local(*list) && *without_site(index) == Expression::Local(*at);
    let [Statement::Evaluate(Expression::Assign(moved, next))] = step.as_slice() else {
        return None;
    };
    let Expression::Binary(Binary::Add, Type::Int, from, by) = without_site(next) else {
        return None;
    };
    let is_next = moved == at && **from == Expression::Local(*at) && **by == Expression::Int(1);
    let mut names = 0;
    each_in(body, &mut |node| each_named(node, &mut |local| names += usize::from(local == *at)));

    (is_row && is_next && names == 1).then_some(Looped { at: *at, row: *row, list: *list })
}

fn lay(function: &mut Function, found: Found) {
    for (local, table) in &found.tables {
        function.locals[local.0] = Type::List(table.element);
    }
    for row in found.rows.keys() {
        function.locals[row.0] = Type::Int;
    }
    walk::statements(&mut function.body, &mut Laid(&found));
    in_blocks(&mut function.body, &mut |statements| {
        statements.retain(|statement| !matches!(statement, Statement::End(local) if found.rows.contains_key(local)));
    });
}

struct Laid<'found>(&'found Found);

impl Change for Laid<'_> {
    fn replaces(&mut self, expression: &mut Expression) -> bool {
        let number = |number: i64| Box::new(Expression::Int(number));
        let laid = match expression {
            Expression::Fixed(..)
                if self.0.written.contains(&std::ptr::from_ref(expression))
                    && let Some(table) = written(expression) =>
            {
                let Expression::Fixed(_, rows) = expression else { return false };
                let values = rows.iter_mut().flat_map(|row| match without_site(row) {
                    Expression::Fixed(_, values) => values.clone(),
                    _ => Vec::new(),
                });

                Expression::Fixed(table.element, values.collect())
            }
            Expression::Count(list) => match without_site(list) {
                Expression::Local(list) if let Some(table) = self.0.tables.get(list) => Expression::Int(table.rows),
                _ => return false,
            },
            Expression::Index(list, at, kind) => {
                let Expression::Local(list) = without_site(list) else {
                    return false;
                };
                if let Some(table) = self.0.tables.get(list) {
                    Expression::Binary(Binary::Multiply, Type::Int, at.clone(), number(table.wide))
                } else if let Some(table) = self.0.rows.get(list)
                    && let Expression::Int(at) = without_site(at)
                {
                    let first = Box::new(Expression::Local(*list));
                    let place = Expression::Binary(Binary::Add, Type::Int, first, number(*at));

                    Expression::Index(Box::new(Expression::Local(*table)), Box::new(place), *kind)
                } else {
                    return false;
                }
            }
            _ => return false,
        };
        *expression = laid;

        true
    }
}
