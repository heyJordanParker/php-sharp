//! Holds a small table that the source writes, and a loop reads row by row, as one list.
//!
//! `for (const move of [[0, 1], [1, 0]])` reads each row through an address of its own, and counts one holder more and
//! one less of it. Every row has as many values there, and the loop asks each for a place the source writes. So the
//! table can be the list of all its values, and a row the place where its own start.

use mago_hash::HashMap;

use crate::llvm::borrow::changed_by;
use crate::mir::Binary;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::take::bare;
use crate::take::bare_mut;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each_child;
use crate::walk::each_in;
use crate::walk::parts;

/// A table in a local: how many rows it has, how many values each, and how a list holds these.
#[derive(Debug, Clone, Copy)]
struct Table {
    rows: usize,
    width: usize,
    element: Element,
}

/// The tables of a function, each in the local that the source gives it and the one that a loop reads it from, and the
/// local of each row with the one of its table.
#[derive(Default)]
struct Tables {
    tables: HashMap<Local, Table>,
    rows: HashMap<Local, (Local, Table)>,
}

pub(crate) fn lay(program: &mut Program) {
    for function in &mut program.functions {
        let tables = tables(function);
        if tables.rows.is_empty() {
            continue;
        }
        for (local, table) in &tables.tables {
            function.locals[local.0] = Type::List(table.element);
        }
        for local in tables.rows.keys() {
            function.locals[local.0] = Type::Int;
        }
        for statement in &mut function.body {
            tables.statement(statement);
        }
    }
}

/// The table the expression writes.
fn written(expression: &Expression) -> Option<Table> {
    let Expression::List(Element::Counted, rows) = bare(expression) else {
        return None;
    };
    let mut table = None;
    for row in rows {
        let Expression::List(element, values) = bare(row) else {
            return None;
        };
        let (element, width) = (*element, values.len());
        match table {
            None => table = Some(Table { rows: rows.len(), width, element }),
            Some(first) if (first.width, first.element) != (width, element) => return None,
            Some(_) => {}
        }
    }

    table.filter(|table| table.width > 0)
}

const fn local_of(expression: &Expression) -> Option<Local> {
    match expression {
        Expression::Local(local) => Some(*local),
        _ => None,
    }
}

/// Whether the local starts at 0 and only ever goes one further.
fn counts_up(function: &Function, local: Local) -> bool {
    let mut counts = true;
    each_in(&function.body, &mut |node| {
        changed_by(node, &mut |changed| {
            counts &= changed != local
                || match node {
                    Node::Statement(Statement::Set(_, value)) => bare(value) == &Expression::Int(0),
                    Node::Expression(Expression::Assign(_, value)) => matches!(
                        bare(value),
                        Expression::Binary(Binary::Add, Type::Int, one, other)
                            if bare(one) == &Expression::Local(local) && bare(other) == &Expression::Int(1)
                    ),
                    _ => false,
                };
        });
    });

    counts
}

fn tables(function: &Function) -> Tables {
    let mut writes: HashMap<Local, usize> = HashMap::default();
    let mut found = Tables::default();
    each_in(&function.body, &mut |node| {
        changed_by(node, &mut |local| *writes.entry(local).or_default() += 1);
        if let Node::Statement(Statement::Set(local, value)) = node
            && let Some(table) = written(value)
        {
            found.tables.insert(*local, table);
        }
    });
    if found.tables.is_empty() {
        return found;
    }
    let is_settled = |local: &Local| local.0 >= function.parameters && writes.get(local) == Some(&1);
    found.tables.retain(|local, _| is_settled(local));
    each_in(&function.body, &mut |node| {
        if let Node::Statement(Statement::Set(local, value)) = node
            && let Some(table) = local_of(bare(value)).and_then(|from| found.tables.get(&from).copied())
            && is_settled(local)
        {
            found.tables.insert(*local, table);
        }
    });
    each_in(&function.body, &mut |node| {
        if let Node::Statement(Statement::Loop { condition, body, .. }) = node
            && let Some((row, index, table)) = found.row_of(condition, body)
            && is_settled(&row)
            && counts_up(function, index)
        {
            found.rows.insert(row, table);
        }
    });
    // A table or a row that anything else reads stays as it is, and so does what is made of it.
    while let Some(other) = found.other_read(function) {
        let gone = found.family(function, other);
        found.tables.retain(|local, _| !gone.contains(local));
        found.rows.retain(|local, _| !gone.contains(local));
    }

    found
}

impl Tables {
    /// The local that the loop over a table holds each row in, the one that counts them, and the table, where the loop
    /// reads a row at each place.
    fn row_of(&self, condition: &Expression, body: &[Statement]) -> Option<(Local, Local, (Local, Table))> {
        let Expression::Binary(Binary::Less, Type::Int, index, count) = condition else {
            return None;
        };
        let (Expression::Local(index), Expression::Count(list)) = (&**index, &**count) else {
            return None;
        };
        let list = local_of(list)?;
        let Some(Statement::Set(row, Expression::Index(from, at, _))) = body.first() else {
            return None;
        };
        let reads = local_of(from) == Some(list) && local_of(at) == Some(*index);

        reads.then(|| Some((*row, *index, (list, *self.tables.get(&list)?)))).flatten()
    }

    /// The place the expression reads of a row, where the row has it.
    fn place(&self, expression: &Expression) -> Option<(Local, i64)> {
        let Expression::Index(row, place, _) = expression else {
            return None;
        };
        let (row, Expression::Int(place)) = (local_of(bare(row))?, bare(place)) else {
            return None;
        };
        let width = self.rows.get(&row)?.1.width;

        usize::try_from(*place).is_ok_and(|place| place < width).then_some((row, *place))
    }

    /// A table or a row that the function reads in another way than a loop over the table does.
    fn other_read(&self, function: &Function) -> Option<Local> {
        let mut reads: HashMap<Local, isize> = HashMap::default();
        each_in(&function.body, &mut |node| match node {
            Node::Expression(Expression::Local(local)) => *reads.entry(*local).or_default() += 1,
            Node::Expression(Expression::Count(list)) => {
                if let Some(local) = local_of(bare(list)) {
                    *reads.entry(local).or_default() -= 1;
                }
            }
            Node::Statement(Statement::Set(held, value)) if let Some(from) = local_of(bare(value)) => {
                if self.tables.contains_key(held) {
                    *reads.entry(from).or_default() -= 1;
                }
            }
            Node::Statement(Statement::Set(held, Expression::Index(list, ..))) if self.rows.contains_key(held) => {
                if let Some(local) = local_of(list) {
                    *reads.entry(local).or_default() -= 1;
                }
            }
            Node::Expression(expression) if let Some((row, _)) = self.place(expression) => {
                *reads.entry(row).or_default() -= 1;
            }
            _ => {}
        });

        self.tables
            .keys()
            .chain(self.rows.keys())
            .copied()
            .find(|local| reads.get(local).is_some_and(|reads| *reads > 0))
    }

    /// The local with every other that holds the same table or a row of it.
    fn family(&self, function: &Function, local: Local) -> Vec<Local> {
        let mut family = vec![local];
        let mut known = 0;
        while known < family.len() {
            known = family.len();
            each_in(&function.body, &mut |node| {
                let Node::Statement(Statement::Set(held, value)) = node else {
                    return;
                };
                let from = match bare(value) {
                    Expression::Index(list, ..) if self.rows.contains_key(held) => local_of(bare(list)),
                    value if self.tables.contains_key(held) => local_of(value),
                    _ => None,
                };
                let Some(from) = from else {
                    return;
                };
                for (one, other) in [(from, *held), (*held, from)] {
                    if family.contains(&one) && !family.contains(&other) {
                        family.push(other);
                    }
                }
            });
        }

        family
    }

    fn statement(&self, statement: &mut Statement) {
        if let Statement::Set(held, value) = statement {
            if self.tables.contains_key(held)
                && let Expression::List(element, rows) = bare_mut(value)
                && let Some(table) = self.tables.get(held)
            {
                let values = rows.drain(..).flat_map(|mut row| match bare_mut(&mut row) {
                    Expression::List(_, values) => std::mem::take(values),
                    _ => Vec::new(),
                });
                (*rows, *element) = (values.collect(), table.element);
            }
            if let Some((_, table)) = self.rows.get(held)
                && let Expression::Index(_, index, _) = value
            {
                let index = std::mem::replace(&mut **index, Expression::Int(0));
                let width = Box::new(Expression::Int(table.width as i64));
                *value = Expression::Binary(Binary::Multiply, Type::Int, Box::new(index), width);
            }
        }
        parts(statement, &mut |child| self.child(child));
    }

    fn child(&self, child: Child<'_>) {
        match child {
            Child::Statement(statement) => self.statement(statement),
            Child::Statements(statements) => {
                for statement in statements {
                    self.statement(statement);
                }
            }
            Child::Expression(expression) => self.expression(expression),
            Child::Place(_) => each_child(child, &mut |expression| self.expression(expression)),
        }
    }

    fn expression(&self, expression: &mut Expression) {
        let count = match &*expression {
            Expression::Count(list) => local_of(bare(list)).and_then(|local| {
                let rows = self.tables.get(&local).map(|table| table.rows);

                rows.or_else(|| Some(self.rows.get(&local)?.1.width))
            }),
            _ => None,
        };
        if let Some(count) = count {
            *expression = Expression::Int(count as i64);
        } else if let Some((row, place)) = self.place(expression)
            && let Expression::Index(list, index, _) = expression
            && let Some((table, _)) = self.rows.get(&row)
        {
            (**list, **index) = (
                Expression::Local(*table),
                Expression::Binary(
                    Binary::Add,
                    Type::Int,
                    Box::new(Expression::Local(row)),
                    Box::new(Expression::Int(place)),
                ),
            );
        } else {
            children(expression, &mut |child| self.child(child));
        }
    }
}
