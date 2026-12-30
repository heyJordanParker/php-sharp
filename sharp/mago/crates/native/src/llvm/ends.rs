//! Where a function lets go of what its locals hold: after the last statement that reads each, as Rust's moves and
//! Swift's lifetimes do, and not only as the function ends. So a loop that reads one large value after another holds one
//! of them at a time.
//!
//! It is the liveness of compilers, worked out backwards over the statements. A local that lends its value to others is
//! read for as long as they are. A value whose end does something, such as an open file, stays until its function ends,
//! where the source shows that it does.

use std::collections::HashMap;

use super::borrow::Lender;
use super::borrow::changed_by;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Node;
use crate::walk::each;
use crate::walk::each_in;

/// The runtime's functions that give a value whose end does nothing, by how their names start.
const PLAIN: [&str; 7] = [
    "sharp_parse_",
    "sharp_json_",
    "sharp_typed_",
    "sharp_library_row",
    "sharp_look_step",
    "sharp_property_write",
    "sharp_database_column",
];

/// The locals each statement is the last to read.
pub(super) type Ends = HashMap<*const Statement, Vec<Local>>;

/// Whether the end of an object can do something in the program, as that of an open file does.
pub(super) fn end_matters(program: &Program) -> bool {
    let mut matters = program.classes.iter().any(|class| class.destructs || class.numbered);
    for function in &program.functions {
        each_in(&function.body, &mut |node| {
            let Node::Expression(expression) = node else {
                return;
            };
            matters |= match expression {
                Expression::Runtime(symbol, gives, _)
                | Expression::Given(symbol, gives, _)
                | Expression::Mutate(symbol, _, _, Some(gives)) => {
                    matches!(gives, Type::Object | Type::Mixed | Type::Array | Type::Async | Type::Function(_))
                        && !PLAIN.iter().any(|start| symbol.starts_with(start))
                }
                Expression::Named(..) | Expression::Called(..) => true,
                _ => false,
            };
        });
    }

    matters
}

/// Which of the function's locals each statement is the last to read, of those it holds itself.
pub(super) fn ends(function: &Function, lender: &Lender<'_>, matters: bool) -> Ends {
    let is_plain = |kind: Type| match kind {
        Type::Text | Type::List(Element::Word | Element::Byte | Element::Flat(_)) => true,
        kind => kind.is_counted() && !matters,
    };
    let owned: Vec<bool> = function
        .locals
        .iter()
        .enumerate()
        .map(|(local, kind)| is_plain(*kind) && !lender.local(Local(local)))
        .collect();
    let mut known = !function.asynchronous && function.yields.is_none() && owned.contains(&true);
    let mut from = vec![Vec::new(); owned.len()];
    let mut borrows = |local: &Local, value: &Expression| {
        if lender.local(*local) {
            each(value, &mut |node| {
                if let Node::Expression(Expression::Local(lent)) = node {
                    from[local.0].push(lent.0);
                }
            });
        }
    };
    each_in(&function.body, &mut |node| match node {
        Node::Statement(
            Statement::Frame(..)
            | Statement::Global(_)
            | Statement::Label(_)
            | Statement::Goto(_)
            | Statement::ForEach { .. },
        )
        | Node::Expression(Expression::Address(_)) => known = false,
        Node::Statement(Statement::Set(local, value)) => borrows(local, value),
        Node::Expression(Expression::Assign(local, value)) => borrows(local, value),
        _ => {}
    });
    if !known {
        return Ends::default();
    }
    let mut lives = Lives { owned, from, loops: Vec::new(), held: Set::default(), found: Ends::default() };
    lives.block(&function.body, Set::default());

    lives.found
}

/// The locals that are read later.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Set(Vec<u64>);

impl Set {
    fn has(&self, local: usize) -> bool {
        self.0.get(local / 64).is_some_and(|word| word & (1 << (local % 64)) != 0)
    }

    /// Adds the local, and says whether it is new.
    fn add(&mut self, local: usize) -> bool {
        if self.has(local) {
            return false;
        }
        if self.0.len() <= local / 64 {
            self.0.resize(local / 64 + 1, 0);
        }
        self.0[local / 64] |= 1 << (local % 64);

        true
    }

    fn remove(&mut self, local: usize) {
        if let Some(word) = self.0.get_mut(local / 64) {
            *word &= !(1 << (local % 64));
        }
    }

    fn join(&mut self, other: &Set) {
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
        for (word, more) in self.0.iter_mut().zip(&other.0) {
            *word |= more;
        }
    }
}

struct Lives {
    /// Whether the function lets go of the local.
    owned: Vec<bool>,
    /// The locals whose values each one may only borrow.
    from: Vec<Vec<usize>>,
    /// What is read after each loop around the statement, and at its next turn, the innermost last.
    loops: Vec<(Set, Set)>,
    /// What a `catch` or a `finally` around the statement reads.
    held: Set,
    found: Ends,
}

impl Lives {
    /// Adds the local and each it borrows from.
    fn reads(&self, local: usize, live: &mut Set) {
        let mut pending = vec![local];
        while let Some(local) = pending.pop() {
            if live.add(local) {
                pending.extend(&self.from[local]);
            }
        }
    }

    fn node(&self, node: Node<'_>, live: &mut Set) {
        match node {
            Node::Expression(Expression::Local(local) | Expression::Valid(local) | Expression::Current(local, _)) => {
                self.reads(local.0, live);
            }
            node => changed_by(node, &mut |local| self.reads(local.0, live)),
        }
    }

    /// Adds what working the expression out reads, and what is read where it leaves a loop.
    fn expression(&self, expression: &Expression, live: &mut Set) {
        each(expression, &mut |node| {
            self.node(node, live);
            if matches!(node, Node::Expression(Expression::Leave(..))) {
                self.leaving(live);
            }
        });
    }

    fn leaving(&self, live: &mut Set) {
        for (after, next) in &self.loops {
            live.join(after);
            live.join(next);
        }
    }

    /// What is read from the start of the statements on, where `live` is read after them.
    fn block(&mut self, statements: &[Statement], mut live: Set) -> Set {
        for statement in statements.iter().rev() {
            live = self.statement(statement, live);
        }

        live
    }

    fn statement(&mut self, statement: &Statement, mut live: Set) -> Set {
        let mut leaves = false;
        let mut named = Set::default();
        each_in(std::slice::from_ref(statement), &mut |node| {
            self.node(node, &mut named);
            leaves |= matches!(node, Node::Expression(Expression::Leave(..)));
        });
        live.join(&self.held);
        if leaves {
            self.leaving(&mut live);
        }
        let ended = (0..self.owned.len()).filter(|&local| self.owned[local] && named.has(local) && !live.has(local));
        // A loop is walked again with more that is read later, so the last walk says what holds.
        self.found.insert(std::ptr::from_ref(statement), ended.map(Local).collect());

        match statement {
            Statement::Set(local, value) => {
                if !self.held.has(local.0) {
                    live.remove(local.0);
                }
                self.expression(value, &mut live);
            }
            Statement::If { condition, then, otherwise } => {
                let otherwise = self.block(otherwise, live.clone());
                live = self.block(then, live);
                live.join(&otherwise);
                self.expression(condition, &mut live);
            }
            Statement::Loop { condition, body, step, test_first } => {
                let mut test = live.clone();
                self.expression(condition, &mut test);
                loop {
                    let next = self.block(step, test.clone());
                    self.loops.push((live.clone(), next.clone()));
                    let turn = self.block(body, next.clone());
                    self.loops.pop();
                    let mut more = test.clone();
                    more.join(&turn);
                    // The condition can go on with the next turn.
                    more.join(&next);
                    if more == test {
                        live = if *test_first { test } else { turn };
                        break;
                    }
                    test = more;
                }
            }
            Statement::Break(out) | Statement::Continue(out) => {
                live = self.held.clone();
                let at = self.loops.len().checked_sub(out + 1).and_then(|at| self.loops.get(at));
                if let Some((after, next)) = at {
                    live.join(if matches!(statement, Statement::Break(_)) { after } else { next });
                }
            }
            Statement::Return(value) => {
                live = self.held.clone();
                if let Some(value) = value {
                    self.expression(value, &mut live);
                }
            }
            Statement::Throw(value) => {
                live = self.held.clone();
                self.expression(value, &mut live);
            }
            Statement::Try { body, catches, finally } => {
                // The `finally` runs before each way out of the `try`.
                let mut past = live.clone();
                self.leaving(&mut past);
                let last = self.block(finally, past);
                let outer = self.held.clone();
                self.held.join(&last);
                let mut caught = last.clone();
                for catch in catches {
                    caught.join(&self.block(&catch.body, last.clone()));
                }
                self.held.join(&caught);
                live = self.block(body, last);
                live.join(&caught);
                self.held = outer;
            }
            _ => live.join(&named),
        }

        live
    }
}
