//! Holds a `List` of tuples or other small objects as one `List` for each of their places.
//!
//! A tuple is an object, so a list of them is a list of addresses, and each read of one goes there and back. Where a
//! function alone reads and changes such a list, as a search does with the places it has yet to visit, no tuple needs to
//! be made: each place of the tuple has a list of its own, and code that takes a tuple apart reads its parts from them.

use std::collections::BTreeMap;

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::without_site;
use super::scattered::is_open;
use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

/// The most places a tuple has whose lists stand apart.
const MOST: usize = 4;

const REMOVE: &str = "sharp_list_remove_at_references";
const CLEAR: &str = "sharp_list_clear_references";

pub(super) fn with_lanes(mut program: Program) -> Program {
    let classes = &program.classes;
    for function in &mut program.functions {
        let lists = function.locals.iter().skip(function.parameters);
        if lists.into_iter().any(|kind| *kind == Type::List(Element::Counted))
            && let Some(changed) = in_function(function, classes)
        {
            *function = changed;
        }
    }

    program
}

fn in_function(function: &Function, classes: &[Class]) -> Option<Function> {
    let mut total = Names(vec![0; function.locals.len()]);
    walk::statements(&mut function.body.clone(), &mut total);
    let is_candidate = |(place, kind): (usize, &Type)| {
        let held = matches!(kind, Type::List(Element::Counted) | Type::Tuple(_) | Type::Object);

        (place >= function.parameters && held && total.0[place] > 0).then_some(None)
    };
    let mut known = Known {
        classes,
        kinds: &function.locals,
        held: function.locals.iter().enumerate().map(is_candidate).collect(),
        matched: Vec::new(),
        changed: true,
    };
    while known.changed {
        known.changed = false;
        known.matched = vec![0; function.locals.len()];
        each_in(&function.body, &mut |node| known.node(node));
        for (place, &named) in total.0.iter().enumerate() {
            if known.held[place].is_some() && known.matched[place] != named {
                known.held[place] = None;
                known.changed = true;
            }
        }
        // A class nothing tells is known for good only once nothing else changes.
        if !known.changed {
            for held in &mut known.held {
                if *held == Some(None) {
                    *held = None;
                    known.changed = true;
                }
            }
        }
    }
    let is_list = |place: usize| known.held[place].is_some() && matches!(function.locals[place], Type::List(_));
    if !(0..known.held.len()).any(is_list) {
        return None;
    }
    let mut changed = function.clone();
    let mut lanes = Lanes { of: BTreeMap::new(), locals: function.locals.clone() };
    for (place, held) in known.held.iter().enumerate() {
        let Some(Some(class)) = held else {
            continue;
        };
        let list = matches!(function.locals[place], Type::List(_));
        let kinds = classes[class.0].fields.clone();
        let locals = kinds.iter().map(|&kind| lanes.local(if list { Type::List(kind.element()) } else { kind }));
        let locals = locals.collect();
        lanes.of.insert(place, Lane { locals, kinds });
    }
    let body = lanes.statements(std::mem::take(&mut changed.body));
    changed.body = body;
    changed.locals = lanes.locals;
    let mut left = Names(vec![0; changed.locals.len()]);
    walk::statements(&mut changed.body, &mut left);

    // A tuple a part of an expression sets, which no statement can take apart, leaves the function as it is.
    lanes.of.keys().all(|&place| left.0[place] == 0).then_some(changed)
}

/// How many places name each local.
struct Names(Vec<usize>);

impl Change for Names {
    fn local(&mut self, local: &mut Local) {
        self.0[local.0] += 1;
    }
}

/// Which locals hold tuples and lists of them that only code this file changes reads, and of which class.
struct Known<'function> {
    classes: &'function [Class],
    kinds: &'function [Type],
    held: Vec<Option<Option<ClassId>>>,
    matched: Vec<usize>,
    changed: bool,
}

impl Known<'_> {
    fn is_list(&self, local: Local) -> bool {
        self.held[local.0].is_some() && matches!(self.kinds[local.0], Type::List(_))
    }

    /// The class of the object the expression makes with a value for each field.
    fn whole(&self, value: &Expression) -> Option<ClassId> {
        let (class, parts) = literal(value)?;

        (parts.len() == self.classes[class.0].fields.len()).then_some(class)
    }

    fn is_tuple(&self, local: Local) -> bool {
        self.held[local.0].is_some() && matches!(self.kinds[local.0], Type::Tuple(_) | Type::Object)
    }

    /// Notes that the local holds tuples of the class, and that one of the places that name it is understood.
    fn has(&mut self, local: Local, class: ClassId) {
        let fields = &self.classes[class.0].fields;
        let open = is_open(&self.classes[class.0]);
        let plain = |kind: &Type| {
            matches!(kind, Type::Int | Type::Float | Type::Bool | Type::Text | Type::Object | Type::List(_))
        };
        if !open || fields.len() > MOST || !fields.iter().all(plain) {
            return;
        }
        match self.held[local.0] {
            Some(None) => {
                self.held[local.0] = Some(Some(class));
                self.changed = true;
            }
            Some(Some(known)) if self.classes[known.0].fields != *fields => return,
            _ => {}
        }
        self.matched[local.0] += 1;
    }

    /// As [`Self::has`] of two locals that hold the same tuples.
    fn share(&mut self, one: Local, other: Local) {
        match (self.held[one.0].flatten(), self.held[other.0].flatten()) {
            (Some(class), None) | (None, Some(class)) => {
                self.has(one, class);
                self.has(other, class);
            }
            (Some(first), Some(second)) => {
                if self.classes[first.0].fields == self.classes[second.0].fields {
                    self.has(one, first);
                    self.has(other, second);
                }
            }
            (None, None) => {
                self.matched[one.0] += 1;
                self.matched[other.0] += 1;
            }
        }
    }

    fn node(&mut self, node: Node<'_>) {
        match node {
            Node::Statement(Statement::Set(local, value)) => self.set(*local, value),
            Node::Expression(Expression::Assign(local, value)) => self.set(*local, value),
            Node::Statement(Statement::Append(Place::Local(list), value)) if self.is_list(*list) => {
                self.adds(*list, value);
            }
            Node::Expression(Expression::SetElement(place, _, value)) => {
                if let Place::Local(list) = place.as_ref()
                    && self.is_list(*list)
                {
                    self.adds(*list, value);
                }
            }
            Node::Statement(Statement::Evaluate(value)) => {
                if let Expression::Mutate(REMOVE | CLEAR, place, ..) = without_site(value)
                    && let Place::Local(list) = place.as_ref()
                    && self.is_list(*list)
                {
                    self.matched[list.0] += 1;
                }
            }
            Node::Expression(Expression::Count(list)) => {
                if let Expression::Local(list) = without_site(list)
                    && self.is_list(*list)
                {
                    self.matched[list.0] += 1;
                }
            }
            Node::Expression(Expression::Field(object, class, _)) => match without_site(object) {
                Expression::Local(tuple) if self.is_tuple(*tuple) => self.has(*tuple, *class),
                Expression::Index(list, ..) => {
                    if let Expression::Local(list) = without_site(list)
                        && self.is_list(*list)
                    {
                        self.has(*list, *class);
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn set(&mut self, local: Local, value: &Expression) {
        if self.is_tuple(local) {
            self.adds(local, value);
        } else if self.is_list(local) {
            match without_site(value) {
                Expression::Local(other) if self.is_list(*other) => self.share(local, *other),
                Expression::List(_, items) => {
                    let classes: Vec<_> = items.iter().filter_map(|item| self.whole(item)).collect();
                    match classes.first() {
                        None if items.is_empty() => self.matched[local.0] += 1,
                        Some(&class)
                            if classes.len() == items.len()
                                && classes
                                    .iter()
                                    .all(|other| self.classes[other.0].fields == self.classes[class.0].fields) =>
                        {
                            self.has(local, class);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    /// Notes what becomes the tuple `into` holds, or the last or another one of the list it holds.
    fn adds(&mut self, into: Local, value: &Expression) {
        if let Some(class) = self.whole(value) {
            self.has(into, class);
            return;
        }
        let from = match without_site(value) {
            // A list is asked whether it is empty before one is removed.
            Expression::Conditional(_, refused, found) if matches!(without_site(refused), Expression::Throw(..)) => {
                return self.adds(into, found);
            }
            Expression::Local(tuple) if self.is_tuple(*tuple) => *tuple,
            Expression::Index(list, ..) => match without_site(list) {
                Expression::Local(list) if self.is_list(*list) => *list,
                _ => return,
            },
            Expression::Mutate(REMOVE, place, _, Some(_)) => match place.as_ref() {
                Place::Local(list) if self.is_list(*list) => *list,
                _ => return,
            },
            _ => return,
        };
        self.share(into, from);
    }
}

/// The class and the parts of a tuple the expression makes.
pub(super) fn literal(value: &Expression) -> Option<(ClassId, &[(usize, Expression)])> {
    let Expression::Initialize(made, class, parts) = without_site(value) else {
        return None;
    };
    let in_order = parts.iter().enumerate().all(|(place, (field, _))| place == *field);

    (in_order && matches!(without_site(made), Expression::Allocate(_))).then_some((*class, parts))
}

/// The locals that hold each place of what a local held, and their types in a tuple.
#[derive(Clone)]
struct Lane {
    locals: Vec<Local>,
    kinds: Vec<Type>,
}

struct Lanes {
    of: BTreeMap<usize, Lane>,
    locals: Vec<Type>,
}

impl Change for Lanes {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let read = match &*found {
            Expression::Count(list) => match without_site(list) {
                Expression::Local(list) => {
                    self.of.get(&list.0).map(|lane| Expression::Count(Box::new(Expression::Local(lane.locals[0]))))
                }
                _ => None,
            },
            Expression::Field(object, _, place) => match without_site(object) {
                Expression::Local(tuple) => self.of.get(&tuple.0).map(|lane| Expression::Local(lane.locals[*place])),
                Expression::Index(list, index, _) => match without_site(list) {
                    Expression::Local(list) => self.of.get(&list.0).cloned().map(|lane| {
                        let mut index = index.as_ref().clone();
                        walk::expression(&mut index, self);
                        let list = Box::new(Expression::Local(lane.locals[*place]));

                        sited(object, Expression::Index(list, Box::new(index), lane.kinds[*place]))
                    }),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        let Some(read) = read else {
            return false;
        };
        *found = read;

        true
    }
}

/// `value` with the sites `like` stands at.
pub(super) fn sited(like: &Expression, value: Expression) -> Expression {
    match like {
        Expression::At(site, inner) => Expression::At(site.clone(), Box::new(sited(inner, value))),
        _ => value,
    }
}

impl Lanes {
    fn local(&mut self, kind: Type) -> Local {
        self.locals.push(kind);

        Local(self.locals.len() - 1)
    }

    fn statements(&mut self, body: Vec<Statement>) -> Vec<Statement> {
        let mut written = Vec::with_capacity(body.len());
        for mut statement in body {
            match &mut statement {
                Statement::If { then, otherwise, .. } => {
                    *then = self.statements(std::mem::take(then));
                    *otherwise = self.statements(std::mem::take(otherwise));
                }
                Statement::Loop { body, step, .. } => {
                    *body = self.statements(std::mem::take(body));
                    *step = self.statements(std::mem::take(step));
                }
                Statement::ForEach { body, .. } => *body = self.statements(std::mem::take(body)),
                Statement::Try { body, catches, finally } => {
                    *body = self.statements(std::mem::take(body));
                    for catch in catches {
                        catch.body = self.statements(std::mem::take(&mut catch.body));
                    }
                    *finally = self.statements(std::mem::take(finally));
                }
                _ => {
                    if let Some(parts) = self.apart(&statement) {
                        written.extend(parts);
                        continue;
                    }
                }
            }
            walk::statements(std::slice::from_mut(&mut statement), self);
            written.push(statement);
        }

        written
    }

    /// The statement as one for each place of the tuples it works on, or none where it works on none.
    fn apart(&mut self, statement: &Statement) -> Option<Vec<Statement>> {
        let mut written = Vec::new();
        match statement {
            Statement::Set(local, value) => self.set(*local, value, &mut written)?,
            Statement::Append(Place::Local(list), value) => {
                let lane = self.of.get(&list.0)?.clone();
                let parts = self.parts(&lane, value, &mut written)?;
                let lists = lane.locals.iter().map(|&list| Place::Local(list));
                written.extend(lists.zip(parts).map(|(list, part)| Statement::Append(list, part)));
            }
            Statement::Evaluate(value) => match without_site(value) {
                Expression::Assign(local, set) => self.set(*local, set, &mut written)?,
                Expression::SetElement(place, index, set) => {
                    let Place::Local(list) = place.as_ref() else {
                        return None;
                    };
                    let lane = self.of.get(&list.0)?.clone();
                    let index = self.held(index, Type::Int, &mut written);
                    let parts = self.parts(&lane, set, &mut written)?;
                    for (&list, part) in lane.locals.iter().zip(parts) {
                        let place = Box::new(Place::Local(list));
                        let set = Expression::SetElement(place, Box::new(index.clone()), Box::new(part));
                        written.push(Statement::Evaluate(sited(value, set)));
                    }
                }
                Expression::Mutate(symbol @ (REMOVE | CLEAR), place, given, removed) => {
                    let Place::Local(list) = place.as_ref() else {
                        return None;
                    };
                    let lane = self.of.get(&list.0)?.clone();
                    let given: Vec<_> = given.iter().map(|given| self.held(given, Type::Int, &mut written)).collect();
                    for (&list, &kind) in lane.locals.iter().zip(&lane.kinds) {
                        let removed = removed.map(|_| kind);
                        let place = Box::new(Place::Local(list));
                        let change = Expression::Mutate(symbol_of(symbol, kind), place, given.clone(), removed);
                        written.push(Statement::Evaluate(sited(value, change)));
                    }
                }
                _ => return None,
            },
            _ => return None,
        }

        Some(written)
    }

    fn set(&mut self, local: Local, value: &Expression, written: &mut Vec<Statement>) -> Option<()> {
        let lane = self.of.get(&local.0)?.clone();
        let parts = match without_site(value) {
            Expression::List(_, items) => {
                let mut lists: Vec<Vec<Expression>> = vec![Vec::new(); lane.locals.len()];
                for item in items {
                    for (list, part) in lists.iter_mut().zip(self.parts(&lane, item, written)?) {
                        list.push(part);
                    }
                }
                let list = |(list, kind): (Vec<Expression>, &Type)| Expression::List(kind.element(), list);

                lists.into_iter().zip(&lane.kinds).map(list).collect()
            }
            _ => self.parts(&lane, value, written)?,
        };
        written.extend(lane.locals.iter().zip(parts).map(|(&local, part)| Statement::Set(local, part)));

        Some(())
    }

    /// What gives each place of the tuple `value` gives, or of the list it holds, once the statements it adds ran.
    fn parts(&mut self, lane: &Lane, value: &Expression, written: &mut Vec<Statement>) -> Option<Vec<Expression>> {
        if let Some((_, parts)) = literal(value) {
            let given = parts.iter().zip(&lane.kinds);

            return Some(given.map(|((_, part), &kind)| self.held(part, kind, written)).collect());
        }
        match without_site(value) {
            Expression::Conditional(is_empty, refused, found) => {
                let Expression::Throw(thrown, _) = without_site(refused) else {
                    return None;
                };
                let (mut condition, mut thrown) = (is_empty.as_ref().clone(), thrown.as_ref().clone());
                walk::expression(&mut condition, self);
                walk::expression(&mut thrown, self);
                let thrown = sited(value, Expression::Throw(Box::new(thrown), Type::Int));
                let then = vec![Statement::Evaluate(thrown)];
                written.push(Statement::If { condition, then, otherwise: Vec::new() });

                self.parts(lane, found, written)
            }
            Expression::Local(other) => {
                let other = self.of.get(&other.0)?;

                Some(other.locals.iter().map(|&local| Expression::Local(local)).collect())
            }
            Expression::Index(list, index, _) => {
                let Expression::Local(list) = without_site(list) else {
                    return None;
                };
                let from = self.of.get(&list.0)?.clone();
                let index = self.held(index, Type::Int, written);
                let mut parts = Vec::new();
                for (&list, &kind) in from.locals.iter().zip(&from.kinds) {
                    let list = Box::new(Expression::Local(list));
                    let read = sited(value, Expression::Index(list, Box::new(index.clone()), kind));
                    parts.push(self.put(read, kind, written));
                }

                Some(parts)
            }
            Expression::Mutate(symbol, place, given, Some(_)) => {
                let Place::Local(list) = place.as_ref() else {
                    return None;
                };
                let from = self.of.get(&list.0)?.clone();
                let given: Vec<_> = given.iter().map(|given| self.held(given, Type::Int, written)).collect();
                let mut parts = Vec::new();
                for (&list, &kind) in from.locals.iter().zip(&from.kinds) {
                    let place = Box::new(Place::Local(list));
                    let change = Expression::Mutate(symbol_of(symbol, kind), place, given.clone(), Some(kind));
                    parts.push(self.put(sited(value, change), kind, written));
                }

                Some(parts)
            }
            _ => None,
        }
    }

    /// Reads the value once, before what comes next.
    fn held(&mut self, value: &Expression, kind: Type, written: &mut Vec<Statement>) -> Expression {
        let mut value = value.clone();
        walk::expression(&mut value, self);
        if matches!(value, Expression::Int(_) | Expression::Float(_) | Expression::Bool(_) | Expression::Text(_)) {
            return value;
        }

        self.put(value, kind, written)
    }

    fn put(&mut self, value: Expression, kind: Type, written: &mut Vec<Statement>) -> Expression {
        let local = self.local(kind);
        written.push(Statement::Set(local, value));

        Expression::Local(local)
    }
}

/// The runtime's function that changes a list of values of the type as `symbol` changes one of tuples.
fn symbol_of(symbol: &str, kind: Type) -> &'static str {
    match (symbol, kind.element()) {
        (REMOVE, Element::Word) => "sharp_list_remove_at_words",
        (REMOVE, Element::Byte) => "sharp_list_remove_at_bytes",
        (REMOVE, _) => REMOVE,
        (_, Element::Word) => "sharp_list_clear_words",
        (_, Element::Byte) => "sharp_list_clear_bytes",
        _ => CLEAR,
    }
}
