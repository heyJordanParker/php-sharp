//! The lists that only one place ever holds, which a write changes in place without asking.
//!
//! A write of a `List` asks whether another holder reads it, and copies it for them first. Most lists that code changes
//! have no other holder at any time: a field or a local gets a new list, and all that reads it takes an element or the
//! length. The whole program is known, so this finds those fields and locals.

use mago_hash::HashMap;
use mago_hash::HashSet;

use super::borrow::changed_by;
use super::borrow::growth;
use super::direct;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Node;
use crate::walk::each_in;

pub(super) struct Alone {
    /// The fields, by their class and their index.
    fields: HashSet<(usize, usize)>,
    /// The functions that give a list nothing else holds.
    fresh: HashSet<usize>,
}

/// How often a place is read, and how often only for an element or the length, or whether it can't be alone.
#[derive(Default)]
struct Reads {
    all: isize,
    shared: bool,
}

impl Reads {
    fn is_alone(&self) -> bool {
        self.all == 0 && !self.shared
    }
}

impl Alone {
    pub(super) fn of(program: &Program) -> Self {
        // Each function is taken to give a new list until one is found that does not.
        let fresh = (0..program.functions.len())
            .filter(|&id| matches!(program.functions[id].returns, Some(Type::List(_))))
            .collect();
        let mut found = Self { fresh, fields: HashSet::default() };
        loop {
            let shares: Vec<usize> =
                found.fresh.iter().copied().filter(|&id| !found.gives_new(&program.functions[id])).collect();
            if shares.is_empty() {
                break;
            }
            for id in shares {
                found.fresh.remove(&id);
            }
        }
        if direct::is_known(program) {
            found.fields = found.fields_of(program);
        }

        found
    }

    /// Whether only the place holds its list. `locals` are those of the function, as [`Self::locals`] gives them.
    pub(super) fn holds(&self, place: &Place, locals: &HashSet<Local>) -> bool {
        match place {
            Place::Local(local) => locals.contains(local),
            Place::Field(_, class, index) => self.fields.contains(&(class.0, *index)),
            Place::Element(..) => false,
        }
    }

    /// The locals of the function that hold a list alone.
    pub(super) fn locals(&self, function: &Function) -> HashSet<Local> {
        let mut found: HashMap<Local, Reads> = HashMap::default();
        for (local, kind) in function.locals.iter().enumerate() {
            if local >= function.parameters && matches!(kind, Type::List(_)) {
                found.insert(Local(local), Reads::default());
            }
        }
        if found.is_empty() || function.asynchronous || function.yields.is_some() {
            return HashSet::default();
        }
        let mut tries = false;
        each_in(&function.body, &mut |node| {
            tries |= matches!(node, Node::Statement(Statement::Try { .. }));
            if let Node::Expression(Expression::Local(local)) = node
                && let Some(reads) = found.get_mut(local)
            {
                reads.all += 1;
            }
            if let Some(Expression::Local(local)) = glanced(node)
                && let Some(reads) = found.get_mut(local)
            {
                reads.all -= 1;
            }
            // The list leaves with the function, but for a `finally` that can still change it.
            if let Node::Statement(Statement::Return(Some(value))) = node
                && let Expression::Local(local) = bare(value)
                && let Some(reads) = found.get_mut(local)
            {
                reads.all -= 1;
            }
            if let Some(Expression::Assign(local, value)) = done(node)
                && let Some(reads) = found.get_mut(local)
                && self.is_new(value)
            {
                reads.all -= 1;
            }
            if let Node::Statement(Statement::Set(local, value)) = node {
                if let Some(reads) = found.get_mut(local) {
                    reads.shared |= !self.is_new(value);
                }
            } else {
                gives(node, &mut |local| {
                    if let Some(reads) = found.get_mut(&local) {
                        reads.all += 1;
                    }
                });
            }
        });
        if tries {
            return HashSet::default();
        }

        found.into_iter().filter(|(_, reads)| reads.is_alone()).map(|(local, _)| local).collect()
    }

    /// The list literals of the function that nothing else may hold: what holds each changes it in place without asking.
    /// An empty one has no element to change and no room for one, so only a list that a loop makes room in is new.
    pub(super) fn literals(&self, id: usize, function: &Function) -> HashSet<*const Expression> {
        let locals = self.locals(function);
        let mut changed: HashSet<Local> = HashSet::default();
        each_in(&function.body, &mut |node| match node {
            Node::Statement(Statement::Set(..)) | Node::Expression(Expression::Assign(..)) => {}
            Node::Statement(Statement::Return(Some(value))) if self.fresh.contains(&id) => {
                if let Expression::Local(local) = bare(value) {
                    changed.insert(*local);
                }
            }
            _ => changed_by(node, &mut |local| _ = changed.insert(local)),
        });
        let mut grown: HashSet<Local> = HashSet::default();
        each_in(&function.body, &mut |node| {
            if let Node::Statement(Statement::Loop { condition, body, step, .. }) = node
                && let Some(growth) = growth(condition, body, step)
            {
                grown.extend(growth.lists.iter().map(|(list, _)| *list));
            }
        });
        let mut found = HashSet::default();
        let mut add = |value: &Expression| {
            let value = bare(value);
            if matches!(value, Expression::List(_, values) if !values.is_empty()) {
                found.insert(std::ptr::from_ref(value));
            }
        };
        each_in(&function.body, &mut |node| match node {
            Node::Statement(Statement::Set(local, value)) if locals.contains(local) && changed.contains(local) => {
                add(value);
            }
            Node::Expression(Expression::Assign(local, value)) if locals.contains(local) && changed.contains(local) => {
                add(value);
            }
            Node::Statement(Statement::Return(Some(value))) if self.fresh.contains(&id) => add(value),
            Node::Expression(Expression::SetField(_, class, index, value))
                if self.fields.contains(&(class.0, *index)) =>
            {
                add(value);
            }
            Node::Expression(Expression::Initialize(_, class, values)) => {
                for (index, value) in values {
                    if self.fields.contains(&(class.0, *index)) {
                        add(value);
                    }
                }
            }
            _ => {}
        });

        each_in(&function.body, &mut |node| {
            if let Node::Statement(Statement::Set(local, value)) = node
                && grown.contains(local)
                && matches!(bare(value), Expression::List(..))
            {
                found.insert(std::ptr::from_ref(bare(value)));
            }
        });

        found
    }

    fn gives_new(&self, function: &Function) -> bool {
        if function.asynchronous || function.yields.is_some() {
            return false;
        }
        let locals = self.locals(function);
        let mut new = !function.body.is_empty();
        each_in(&function.body, &mut |node| {
            if let Node::Statement(Statement::Return(Some(value))) = node {
                new &= self.is_new(value) || matches!(bare(value), Expression::Local(local) if locals.contains(local));
            }
            new &= !matches!(node, Node::Expression(Expression::Leave(..)));
        });

        new
    }

    /// Whether the value is a list that nothing else holds.
    fn is_new(&self, value: &Expression) -> bool {
        match bare(value) {
            Expression::List(..) => true,
            Expression::Call(function, _) => self.fresh.contains(&function.0),
            _ => false,
        }
    }

    fn fields_of(&self, program: &Program) -> HashSet<(usize, usize)> {
        let kin = direct::kin(program, &|kind| matches!(kind, Type::List(_)));
        let mut found: HashMap<(usize, usize), Reads> = HashMap::default();
        for (class, held) in program.classes.iter().enumerate() {
            if !held.late.is_empty() || !held.cases.is_empty() || held.interface {
                continue;
            }
            for (index, kind) in held.fields.iter().enumerate() {
                if matches!(kind, Type::List(_)) {
                    found.insert((class, index), Reads::default());
                }
            }
        }
        if found.is_empty() {
            return HashSet::default();
        }
        for function in &program.functions {
            each_in(&function.body, &mut |node| {
                let mut each = |class: usize, index: usize, change: &dyn Fn(&mut Reads)| {
                    for kin in &kin[class] {
                        if let Some(reads) = found.get_mut(&(*kin, index)) {
                            change(reads);
                        }
                    }
                };
                if let Some(Expression::Field(_, class, index)) = glanced(node) {
                    each(class.0, *index, &|reads| reads.all -= 1);
                }
                // What reads an assignment holds the list too, but a statement reads it for nothing.
                if let Some(Expression::SetField(_, class, index, _)) = done(node) {
                    each(class.0, *index, &|reads| reads.all -= 1);
                }
                let Node::Expression(expression) = node else {
                    return;
                };
                match expression {
                    Expression::Field(object, class, index) => {
                        let is_static = matches!(bare(object), Expression::Statics(_));
                        each(class.0, *index, &|reads| {
                            reads.all += 1;
                            reads.shared |= is_static;
                        });
                    }
                    Expression::SetField(_, class, index, value) => {
                        let new = self.is_new(value);
                        each(class.0, *index, &|reads| {
                            reads.all += 1;
                            reads.shared |= !new;
                        });
                    }
                    Expression::Initialize(_, class, values) => {
                        for (index, value) in values {
                            let new = self.is_new(value);
                            each(class.0, *index, &|reads| reads.shared |= !new);
                        }
                    }
                    // A copy of the object holds the same lists, and an object that is its fields is copied at will.
                    Expression::Copy(class, _) => {
                        for index in 0..program.classes[class.0].fields.len() {
                            each(class.0, index, &|reads| reads.shared = true);
                        }
                    }
                    Expression::Value(flat, ..) | Expression::Fields(flat, ..) => {
                        for index in 0..program.classes[flat.class].fields.len() {
                            each(flat.class, index, &|reads| reads.shared = true);
                        }
                    }
                    _ => {}
                }
            });
        }

        found.into_iter().filter(|(_, reads)| reads.is_alone()).map(|(field, _)| field).collect()
    }
}

/// The list that the node reads an element or the length of, where nothing can change the list in between.
fn glanced(node: Node<'_>) -> Option<&Expression> {
    let Node::Expression(expression) = node else {
        return None;
    };

    match expression {
        Expression::Count(list) => Some(bare(list)),
        Expression::Index(list, index, _) | Expression::Find(list, index, _) if is_quiet(index) => Some(bare(list)),
        _ => None,
    }
}

/// The expression that is a statement of its own.
fn done(node: Node<'_>) -> Option<&Expression> {
    match node {
        Node::Statement(Statement::Evaluate(value)) => Some(bare(value)),
        _ => None,
    }
}

/// Whether working the expression out runs none of the program's code and writes nothing.
fn is_quiet(expression: &Expression) -> bool {
    match expression {
        Expression::Int(_) | Expression::Local(_) => true,
        Expression::At(_, value)
        | Expression::Unary(_, value)
        | Expression::Count(value)
        | Expression::TextLength(value)
        | Expression::Field(value, ..)
        | Expression::Part(value, _) => is_quiet(value),
        Expression::Index(one, other, _) => is_quiet(one) && is_quiet(other),
        Expression::Binary(operator, Type::Int, one, other) => {
            !matches!(operator, Binary::Power) && is_quiet(one) && is_quiet(other)
        }
        _ => false,
    }
}

/// Calls `given` with each local the node gives a value other than by a statement that sets it.
fn gives(node: Node<'_>, given: &mut dyn FnMut(Local)) {
    match node {
        // These change the list where it is.
        Node::Expression(Expression::Mutate(..) | Expression::SetElement(..))
        | Node::Statement(Statement::Append(..)) => {}
        _ => changed_by(node, given),
    }
}

fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}
