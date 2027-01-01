//! Which statements can let go of the last holder of a paused body, whose `finally` then runs and may throw.
//!
//! What such a `finally` throws goes on after the statement that let the body go, so the code after each of those looks
//! for it. A statement that only works on numbers, texts and lists of them lets go of no body, so nothing is looked for
//! after one, and a loop of those stays as small as it is in a program with no paused body.

use super::borrow::Lender;
use super::borrow::is_plain;
use super::matters::Matters;
use super::matters::leads;
use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::walk::Node;
use crate::walk::each_in;

/// Which functions can let go of a paused body.
pub(super) struct Closing<'program> {
    /// Whether the program has a body whose end can throw at all.
    closes: bool,
    classes: &'program [Class],
    matters: &'program Matters,
    functions: Vec<bool>,
    /// Whether a method of each slot can.
    slots: Vec<bool>,
}

impl<'program> Closing<'program> {
    pub(super) fn of(
        program: &'program Program,
        lenders: &[Lender<'_>],
        matters: &'program Matters,
        closes: bool,
    ) -> Self {
        let width = program.classes.iter().map(|class| class.methods.len()).max().unwrap_or_default();
        let mut closing = Self {
            closes,
            classes: &program.classes,
            matters,
            functions: vec![closes && program.classes.iter().any(|class| class.destructs); program.functions.len()],
            slots: vec![false; width],
        };
        if !closes {
            return closing;
        }
        for (id, (function, lender)) in program.functions.iter().zip(lenders).enumerate() {
            closing.functions[id] |= function.asynchronous
                || function.yields.is_some()
                || (0..function.locals.len()).any(|local| closing.is_let_go(Local(local), id, function, lender));
        }
        loop {
            let mut changed = false;
            for (id, (function, lender)) in program.functions.iter().zip(lenders).enumerate() {
                if !closing.functions[id] && closing.statements(&function.body, id, function, lender) {
                    closing.functions[id] = true;
                    changed = true;
                }
            }
            for class in &program.classes {
                for (slot, method) in class.methods.iter().enumerate() {
                    changed |= method.is_some_and(|method| closing.functions[method.0])
                        && !std::mem::replace(&mut closing.slots[slot], true);
                }
            }
            if !changed {
                return closing;
            }
        }
    }

    /// Whether the statements of the function can let go of a paused body.
    pub(super) fn statements(
        &self,
        statements: &[Statement],
        id: usize,
        function: &Function,
        lender: &Lender<'_>,
    ) -> bool {
        let mut closes = false;
        // What is thrown goes to a `catch`, which lets go of it.
        let mut thrown = std::ptr::null();
        each_in(statements, &mut |node| {
            if let Node::Statement(Statement::Throw(value)) = node {
                thrown = std::ptr::from_ref(bare(value));
            } else if let Node::Expression(Expression::Throw(value, _)) = node {
                thrown = std::ptr::from_ref(bare(value));
                return;
            }
            closes |= self.closes
                && match node {
                    Node::Expression(value @ Expression::New(_, called, _)) if std::ptr::eq(value, thrown) => {
                        self.functions[called.0]
                    }
                    Node::Expression(value @ Expression::Exception(..)) if std::ptr::eq(value, thrown) => false,
                    node => self.node(node, id, function, lender),
                };
        });

        closes
    }

    /// Whether the function holds what the local has, and so lets go of it.
    pub(super) fn is_let_go(&self, local: Local, id: usize, function: &Function, lender: &Lender<'_>) -> bool {
        self.closes && self.holds(local, id, function) && !lender.local(local) && !lender.is_steady(local)
    }

    fn node(&self, node: Node<'_>, id: usize, function: &Function, lender: &Lender<'_>) -> bool {
        let of = |place: &Place| {
            let mut place = place;
            while let Place::Element(outer, _) = place {
                place = outer;
            }

            match place {
                Place::Field(_, class, index) => self.field(class.0, *index),
                Place::Local(local) => self.holds(*local, id, function),
                Place::Element(..) => true,
            }
        };
        let holds = |value: &Expression| self.matters.value(id, value);
        match node {
            Node::Entered | Node::Left => false,
            Node::Expression(expression) => match expression {
                Expression::Int(_)
                | Expression::Float(_)
                | Expression::Bool(_)
                | Expression::Text(_)
                | Expression::Join(_)
                | Expression::IntToText(_)
                | Expression::Local(_)
                | Expression::Then(..)
                | Expression::Unary(..)
                | Expression::Part(..)
                | Expression::Small(..)
                | Expression::Whole(..)
                | Expression::Case(..)
                | Expression::Field(..)
                | Expression::IsWritten(..)
                | Expression::Facts
                | Expression::ClassOf(_)
                | Expression::Binary(..)
                | Expression::And(..)
                | Expression::Or(..)
                | Expression::Conditional(..)
                | Expression::Statics(_)
                | Expression::Index(..)
                | Expression::Within(..)
                | Expression::Find(..)
                | Expression::Null(_)
                | Expression::Some(_)
                | Expression::Unwrap(_)
                | Expression::IsNull(_)
                | Expression::Lookup(..)
                | Expression::Has(..)
                | Expression::Size(_)
                | Expression::Places(_)
                | Expression::IsGone(..)
                | Expression::EntryKey(..)
                | Expression::EntryValue(..)
                | Expression::Count(_)
                | Expression::At(..)
                | Expression::IntToFloat(_)
                | Expression::FloatToInt(_)
                | Expression::TextLength(_) => false,
                Expression::Assign(local, _) | Expression::Replace(local, _) => {
                    self.is_let_go(*local, id, function, lender)
                }
                Expression::List(..)
                | Expression::ListJoin(..)
                | Expression::Table { .. }
                | Expression::Fields(..)
                | Expression::Allocate(_)
                | Expression::Copy(..) => holds(expression),
                Expression::Value(_, called, _) | Expression::New(_, called, _) => {
                    self.functions[called.0] || holds(expression)
                }
                Expression::SetField(_, class, index, _) => self.field(class.0, *index),
                Expression::Initialize(_, class, values) => values.iter().any(|(index, _)| self.field(class.0, *index)),
                Expression::Call(called, _) => self.functions[called.0] || holds(expression),
                Expression::Invoke(slot, gives, _) => {
                    self.slots.get(*slot).copied().unwrap_or(true) || gives.is_some_and(leads) && holds(expression)
                }
                Expression::Mutate(symbol, place, _, gives) => {
                    !is_plain(symbol) || of(place) || gives.is_some_and(leads) && holds(expression)
                }
                Expression::Put(place, ..)
                | Expression::Remove(place, ..)
                | Expression::Take(place, ..)
                | Expression::SetElement(place, ..) => of(place),
                Expression::Runtime(symbol, gives, _) | Expression::Given(symbol, gives, _) => {
                    !is_plain(symbol) || leads(*gives) && holds(expression)
                }
                _ => true,
            },
            Node::Statement(statement) => match statement {
                Statement::Set(local, _) => self.is_let_go(*local, id, function, lender),
                Statement::Append(place, _) | Statement::Clear(place, _) => of(place),
                Statement::Try { catches, .. } => !catches.is_empty(),
                Statement::Evaluate(_)
                | Statement::Write(_)
                | Statement::WriteLine(_)
                | Statement::If { .. }
                | Statement::Loop { .. }
                | Statement::Break(_)
                | Statement::Continue(_)
                | Statement::Return(_)
                | Statement::Throw(_)
                | Statement::Line(_)
                | Statement::Shown(_)
                | Statement::Inline(_)
                | Statement::Instance => false,
                _ => true,
            },
        }
    }

    fn field(&self, class: usize, index: usize) -> bool {
        self.classes[class].fields.get(index).copied().is_none_or(leads) && self.matters.field(ClassId(class), index)
    }

    fn holds(&self, local: Local, id: usize, function: &Function) -> bool {
        leads(function.locals[local.0]) && self.matters.local(id, local)
    }
}

fn bare(mut value: &Expression) -> &Expression {
    while let Expression::At(_, inner) = value {
        value = inner;
    }

    value
}
