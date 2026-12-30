//! Which locals of a function walk what its parameters lead to and need no count, though the function changes that too.
//!
//! Code that adds to a tree walks down to a place and writes there: `while (next != null) { at = next; … }
//! at.left = new Leaf(key);`. The caller holds the tree, so each object on the way stays until something is written that
//! may let one go. A local that no code reads after such a write, until it is given another value, needs no holder of
//! its own: what it names is there each time it is read.

use super::borrow::Lender;
use super::borrow::Node;
use super::borrow::Written;
use super::borrow::each;
use super::borrow::each_in;
use super::borrow::each_written;
use super::borrow::is_quiet;
use super::borrow::only_reads;
use super::borrow::without_site;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Part;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;

/// Which functions of the program may let an object go that code outside them walks.
#[derive(Debug, Default)]
pub(super) struct Frees {
    functions: Vec<bool>,
    slots: Vec<bool>,
    /// Whether an object runs code as it is freed, so that any release may write anything.
    destructs: bool,
}

impl Frees {
    pub(super) fn of(program: &Program, written: &[Written]) -> Self {
        // A field of one class stands for that of the classes above it and below it, some of which have none there.
        let counted = |&(class, index): &(usize, usize)| {
            program.classes[class].fields.get(index).is_some_and(|field| field.is_counted())
        };
        let functions: Vec<bool> = written.iter().map(|written| written.iter().any(counted)).collect();
        let width = program.classes.iter().map(|class| class.methods.len()).max().unwrap_or_default();
        let runs = |slot: usize| {
            let mut methods = program.classes.iter().filter_map(|class| class.methods.get(slot).copied().flatten());

            methods.any(|method| functions.get(method.0).copied().unwrap_or(true))
        };
        let slots = (0..width).map(runs).collect();

        Self { functions, slots, destructs: program.classes.iter().any(|class| class.destructs) }
    }
}

/// What working an expression out may do to the objects other code walks.
#[derive(Clone, Copy, PartialEq)]
enum Effect {
    Nothing,
    /// Writes one place, and lets go of what stood there as the last thing it does.
    Writes,
    /// Runs code that may.
    Runs,
}

/// Which locals name a value that may be gone, or none where no code runs on.
type State = Option<Vec<bool>>;

struct Flow<'function> {
    frees: &'function Frees,
    program: &'function Program,
    /// The locals that may walk, of those that are left.
    walks: Vec<bool>,
    /// What left the loops around the code, innermost last: what `break` leaves with and what `continue` does.
    loops: Vec<(State, State)>,
    /// Whether the function has code this can't follow.
    unknown: bool,
}

/// Which locals of the function walk.
pub(super) fn walks(program: &Program, frees: &Frees, function: &Function, lender: &Lender<'_>) -> Vec<bool> {
    let nothing = vec![false; function.locals.len()];
    if frees.destructs || lender.constructs() || function.asynchronous || function.yields.is_some() {
        return nothing;
    }
    let counted = |(place, kind): (usize, &Type)| {
        place >= function.parameters && matches!(kind, Type::Object | Type::Text | Type::List(_) | Type::Table { .. })
    };
    let mut walks: Vec<bool> = function.locals.iter().enumerate().map(counted).collect();
    loop {
        let before = walks.clone();
        let held = |local: Local| before[local.0] || (local.0 < function.parameters && lender.is_fixed(local));
        each_in(&function.body, &mut |node| {
            let (local, value) = match node {
                Node::Expression(Expression::Assign(local, value)) => (local, value.as_ref()),
                Node::Statement(Statement::Set(local, value)) => (local, value),
                _ => return each_written(node, &mut |local| walks[local.0] = false),
            };
            walks[local.0] &= leads(value, &held);
        });
        if !walks.contains(&true) {
            return nothing;
        }
        let mut flow = Flow { frees, program, walks: walks.clone(), loops: Vec::new(), unknown: false };
        flow.run(&function.body, Some(nothing.clone()));
        if flow.unknown {
            return nothing;
        }
        walks = flow.walks;
        if walks == before {
            return walks;
        }
    }
}

/// Writes a new object straight to where the next statement stores it, as `next = new Branch(); at.next[letter] = next;`
/// does, so the local that names it can be one that walks.
pub(super) fn with_stored(mut program: Program) -> Program {
    for function in &mut program.functions {
        let mut makes = false;
        each_in(&function.body, &mut |node| {
            makes |= matches!(node, Node::Expression(Expression::SetField(..) | Expression::Put(..)));
        });
        if makes {
            in_statements(&mut function.body);
        }
    }

    program
}

fn in_statements(statements: &mut Vec<Statement>) {
    let mut at = 0;
    while at < statements.len() {
        if let [one, two, ..] = &mut statements[at..]
            && let Some((local, made)) = set(one)
            && matches!(without_site(made), Expression::New(..) | Expression::Initialize(..))
            && let Statement::Evaluate(store) = two
            && let Some(stored) = stored(store, local)
        {
            *stored = std::mem::replace(made, Expression::Int(0));
            *made = std::mem::replace(store, Expression::Int(0));
            statements.remove(at + 1);
        }
        match &mut statements[at] {
            Statement::If { then, otherwise, .. } => {
                in_statements(then);
                in_statements(otherwise);
            }
            Statement::Loop { body, .. } => in_statements(body),
            Statement::Try { body, catches, finally } => {
                in_statements(body);
                for catch in catches {
                    in_statements(&mut catch.body);
                }
                in_statements(finally);
            }
            _ => {}
        }
        at += 1;
    }
}

/// The local a statement sets, and what to.
fn set(statement: &mut Statement) -> Option<(Local, &mut Expression)> {
    fn assigned(expression: &mut Expression) -> Option<(Local, &mut Expression)> {
        match expression {
            Expression::At(_, value) => assigned(value),
            Expression::Assign(local, value) => Some((*local, value)),
            _ => None,
        }
    }

    match statement {
        Statement::Set(local, value) => Some((*local, value)),
        Statement::Evaluate(value) => assigned(value),
        _ => None,
    }
}

/// The value the expression stores in a field, or in a `Map` a field holds, where that is what the local holds and
/// nothing else of it names the local.
fn stored(expression: &mut Expression, local: Local) -> Option<&mut Expression> {
    let other = |expression: &Expression| {
        let mut named = false;
        each(expression, &mut |node| {
            named |= matches!(node, Node::Expression(Expression::Local(other)) if *other == local);
        });

        !named && is_quiet(expression)
    };
    let value = match expression {
        Expression::At(_, value) => return stored(value, local),
        Expression::SetField(object, _, _, value) if other(object) => value,
        Expression::Put(place, key, Some(value), kind) if *kind != Type::Object && other(key) => {
            let mut parts = Vec::new();
            if !parts_of(place, &mut parts) || !parts.iter().all(|part| other(part)) {
                return None;
            }
            value
        }
        _ => return None,
    };

    (**value == Expression::Local(local)).then_some(&mut **value)
}

/// Whether the expression reads what a local that `held` names leads to, and holds nothing new.
fn leads(expression: &Expression, held: &dyn Fn(Local) -> bool) -> bool {
    match expression {
        // What was stored just now is held there.
        Expression::SetField(object, ..) => leads(object, held),
        Expression::Put(place, _, Some(_), kind) if *kind != Type::Object => {
            matches!(place.as_ref(), Place::Field(object, ..) if leads(object, held))
        }
        Expression::Local(local) | Expression::Assign(local, _) => held(*local),
        Expression::Null(_) => true,
        Expression::Field(object, ..) => leads(object, held),
        Expression::Index(list, ..) => leads(list, held),
        Expression::Lookup(table, _, kind, value) => *kind != Type::Object && value.is_counted() && leads(table, held),
        Expression::At(_, value) | Expression::Then(_, value) => leads(value, held),
        Expression::Conditional(_, then, otherwise) => leads(then, held) && leads(otherwise, held),
        _ => false,
    }
}

impl Flow<'_> {
    fn run(&mut self, statements: &[Statement], mut state: State) -> State {
        for statement in statements {
            if state.is_none() || self.unknown {
                return state;
            }
            state = self.statement(statement, state);
        }

        state
    }

    fn statement(&mut self, statement: &Statement, state: State) -> State {
        match statement {
            Statement::Line(_) | Statement::Instance | Statement::Shown(_) | Statement::End(_) => state,
            Statement::Set(local, value) => self.sets(*local, value, state),
            Statement::Evaluate(value) => match without_site(value) {
                Expression::Assign(local, value) => self.sets(*local, value, state),
                _ => self.works_out(&[value], state),
            },
            Statement::WriteLine(parts) => {
                let values: Vec<&Expression> = parts
                    .iter()
                    .filter_map(|part| match part {
                        Part::Text(_) => None,
                        Part::Int(value) | Part::Value(value) => Some(value),
                    })
                    .collect();
                self.works_out(&values, state)
            }
            Statement::Return(value) => {
                if let Some(value) = value {
                    self.works_out(&[value], state);
                }
                None
            }
            Statement::Throw(value) => {
                self.works_out(&[value], state);
                None
            }
            Statement::If { condition, then, otherwise } => {
                let state = self.works_out(&[condition], state);
                let one = self.run(then, state.clone());
                let other = self.run(otherwise, state);
                either(one, other)
            }
            Statement::Loop { condition, body, step, test_first } => {
                let mut entry = state;
                loop {
                    self.loops.push((None, None));
                    let mut left = None;
                    let mut state = entry.clone();
                    if *test_first {
                        state = self.works_out(&[condition], state);
                        left.clone_from(&state);
                    }
                    state = self.run(body, state);
                    let (broke, went_on) = self.loops.pop().unwrap_or_default();
                    state = self.run(step, either(state, went_on));
                    if !test_first {
                        state = self.works_out(&[condition], state);
                        left.clone_from(&state);
                    }
                    let again = either(entry.clone(), state);
                    if again == entry || self.unknown {
                        return either(left, broke);
                    }
                    entry = again;
                }
            }
            Statement::Break(out) | Statement::Continue(out) => {
                let Some(at) = self.loops.len().checked_sub(out + 1) else {
                    self.unknown = true;
                    return None;
                };
                let (broke, went_on) = &mut self.loops[at];
                let left = if matches!(statement, Statement::Break(_)) { broke } else { went_on };
                *left = either(left.take(), state);
                None
            }
            Statement::Append(place, value) => {
                let mut state = self.works_out(&[value], state);
                state = self.place(place, &[value], state);
                state
            }
            Statement::Clear(place) => self.place(place, &[], state),
            _ => {
                self.unknown = true;
                None
            }
        }
    }

    /// The state once the local holds the value, which is there since it was read or stored just now.
    fn sets(&mut self, local: Local, value: &Expression, state: State) -> State {
        let mut state = self.works_out(&[value], state);
        if let Some(state) = &mut state
            && self.effect(value) != Effect::Runs
        {
            state[local.0] = false;
        }

        state
    }

    /// The state once a statement wrote the place.
    fn place(&mut self, place: &Place, values: &[&Expression], state: State) -> State {
        let mut parts = Vec::new();
        let field = parts_of(place, &mut parts);
        let runs = parts.iter().chain(values).any(|part| self.effect(part) != Effect::Nothing);
        if runs {
            for part in parts.iter().chain(values) {
                self.drop_named(part);
            }
        }
        let state = self.works_out(&parts, state);

        if field { stale(state) } else { state }
    }

    /// The state once the expressions are worked out, one after another.
    fn works_out(&mut self, expressions: &[&Expression], state: State) -> State {
        let mut held = state?;
        let effects: Vec<Effect> = expressions.iter().map(|expression| self.effect(expression)).collect();
        for expression in expressions {
            each(expression, &mut |node| {
                if let Node::Expression(Expression::Local(local)) = node
                    && held[local.0]
                {
                    self.walks[local.0] = false;
                }
            });
        }
        if effects.iter().any(|effect| *effect != Effect::Nothing) {
            // A value read before other code runs, or while it does, needs a holder of its own.
            if effects != [Effect::Writes] {
                for expression in expressions {
                    self.drop_named(expression);
                }
            }

            return stale(Some(held));
        }
        for expression in expressions {
            let mut depth = 0;
            each(expression, &mut |node| match node {
                Node::Begin => depth += 1,
                Node::End => depth -= 1,
                Node::Expression(Expression::Assign(local, _)) if depth == 0 => held[local.0] = false,
                _ => {}
            });
        }

        Some(held)
    }

    /// Takes each local the expression names off those that walk.
    fn drop_named(&mut self, expression: &Expression) {
        each(expression, &mut |node| {
            if let Node::Expression(Expression::Local(local) | Expression::Assign(local, _)) = node {
                self.walks[local.0] = false;
            }
        });
    }

    fn effect(&self, expression: &Expression) -> Effect {
        let (mut writes, mut runs) = (0, false);
        each(expression, &mut |node| match self.effect_of(node) {
            Effect::Nothing => {}
            Effect::Writes => writes += 1,
            Effect::Runs => runs = true,
        });
        if runs || writes > 1 {
            return Effect::Runs;
        }
        if writes == 0 {
            return Effect::Nothing;
        }
        if self.effect_of(Node::Expression(without_site(expression))) == Effect::Writes {
            Effect::Writes
        } else {
            Effect::Runs
        }
    }

    /// What the node itself does, beside what its parts do.
    fn effect_of(&self, node: Node<'_>) -> Effect {
        let expression = match node {
            Node::Expression(expression) => expression,
            Node::Begin | Node::End => return Effect::Nothing,
            Node::Statement(_) => return Effect::Runs,
        };
        let when = |frees: bool| if frees { Effect::Runs } else { Effect::Nothing };
        let function = |id: usize| when(self.frees.functions.get(id).copied().unwrap_or(true));
        match expression {
            Expression::Int(_)
            | Expression::Float(_)
            | Expression::Bool(_)
            | Expression::Text(_)
            | Expression::Join(_)
            | Expression::IntToText(_)
            | Expression::Local(_)
            | Expression::Assign(..)
            | Expression::Then(..)
            | Expression::Unary(..)
            | Expression::Allocate(_)
            | Expression::Case(..)
            | Expression::Field(..)
            | Expression::IsWritten(..)
            | Expression::Binary(..)
            | Expression::And(..)
            | Expression::Or(..)
            | Expression::Conditional(..)
            | Expression::List(..)
            | Expression::Fixed(..)
            | Expression::Index(..)
            | Expression::Find(..)
            | Expression::NextEntry(..)
            | Expression::EntryKey(..)
            | Expression::EntryValue(..)
            | Expression::Null(_)
            | Expression::Some(_)
            | Expression::Unwrap(_)
            | Expression::IsNull(_)
            | Expression::Size(_)
            | Expression::Keys(..)
            | Expression::Values(..)
            | Expression::Count(_)
            | Expression::At(..)
            | Expression::IntToFloat(_)
            | Expression::FloatToInt(_)
            | Expression::Within(..)
            | Expression::Numbers(..)
            | Expression::Number(..)
            | Expression::TextLength(_) => Effect::Nothing,
            // An object that is a key runs its own code as the table looks for it.
            Expression::Lookup(_, _, kind, _) | Expression::Has(_, _, kind) | Expression::Table { key: kind, .. } => {
                when(*kind == Type::Object)
            }
            Expression::New(_, constructor, _) => function(constructor.0),
            Expression::Call(called, _) => function(called.0),
            Expression::Invoke(slot, ..) => when(self.frees.slots.get(*slot).copied().unwrap_or(true)),
            Expression::Runtime(symbol, ..) => when(!only_reads(symbol)),
            Expression::SetField(_, class, index, _) => {
                if self.program.classes[class.0].fields[*index].is_counted() {
                    Effect::Writes
                } else {
                    Effect::Nothing
                }
            }
            Expression::SetElement(place, ..) => written(place),
            Expression::Put(place, _, _, kind) | Expression::Remove(place, _, kind) if *kind != Type::Object => {
                written(place)
            }
            Expression::Mutate(symbol, place, ..) if symbol.starts_with("sharp_list_") || only_reads(symbol) => {
                written(place)
            }
            _ => Effect::Runs,
        }
    }
}

/// What a write of the place does: one in a local's own collection lets go of nothing a parameter leads to.
fn written(place: &Place) -> Effect {
    if parts_of(place, &mut Vec::new()) { Effect::Writes } else { Effect::Nothing }
}

/// Adds the expressions of the place, and says whether it stands in a field.
fn parts_of<'place>(place: &'place Place, parts: &mut Vec<&'place Expression>) -> bool {
    match place {
        Place::Local(_) => false,
        Place::Field(object, ..) => {
            parts.push(object);
            true
        }
        Place::Element(outer, index) => {
            let field = parts_of(outer, parts);
            parts.push(index);
            field
        }
    }
}

/// Every value named may be gone now.
fn stale(state: State) -> State {
    state.map(|held| vec![true; held.len()])
}

/// What holds after code that came one way or the other.
fn either(one: State, other: State) -> State {
    match (one, other) {
        (Some(one), Some(other)) => Some(one.iter().zip(&other).map(|(one, other)| *one || *other).collect()),
        (one, other) => one.or(other),
    }
}
