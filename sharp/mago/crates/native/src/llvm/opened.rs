//! Has a function that makes an object only for the next function to open it do what that one does.
//!
//! `Int.parse(text).unwrap()` made an object that says whether the text is an `int`, and holds the number, and the next
//! function took the number out. A copy of the first function gives what the second one does in its place. What an
//! object just made holds is known there, so no object is made for it.

use std::collections::BTreeMap;

use super::borrow::each;
use super::borrow::each_in;
use super::borrow::each_named;
use super::borrow::without_site;
use super::runs_code;
use crate::mir::Binary;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

/// The most parts of a function that opens an object.
const MOST_PARTS: usize = 60;

/// The most objects that one function makes in different places.
const MOST_MADE: usize = 6;

pub(super) fn with_opened(mut program: Program) -> Program {
    if program.classes.iter().any(|class| class.destructs) {
        return program;
    }
    let openers: Vec<bool> = program.functions.iter().map(opens).collect();
    if !openers.contains(&true) {
        return program;
    }
    let setters = program.functions.iter().map(setter).collect();
    let mut calls =
        Calls { functions: std::mem::take(&mut program.functions), openers, setters, both: BTreeMap::new() };
    for at in 0..calls.openers.len() {
        let mut body = std::mem::take(&mut calls.functions[at].body);
        walk::statements(&mut body, &mut calls);
        calls.functions[at].body = body;
    }
    program.functions = calls.functions;

    program
}

/// Whether the function does no more than give what it works out of one object.
fn opens(function: &Function) -> bool {
    let [Statement::Return(Some(value))] = function.body.as_slice() else {
        return false;
    };
    let mut parts = 0;
    each(value, &mut |_| parts += 1);

    function.parameters == 1
        && function.locals[0] == Type::Object
        && !function.asynchronous
        && function.yields.is_none()
        && parts <= MOST_PARTS
}

/// What a constructor that does nothing else gives a field.
#[derive(Clone)]
enum Given {
    Int(i64),
    Parameter(usize),
}

/// The class whose fields the constructor sets, and what it gives each.
struct Setter {
    class: ClassId,
    fields: BTreeMap<usize, Given>,
}

fn setter(function: &Function) -> Option<Setter> {
    let mut class = None;
    let mut fields = BTreeMap::new();
    for statement in &function.body {
        match statement {
            Statement::Return(None) => {}
            Statement::Evaluate(value) => {
                let Expression::SetField(object, of, field, value) = without_site(value) else {
                    return None;
                };
                let given = match without_site(value) {
                    Expression::Int(number) => Given::Int(*number),
                    Expression::Local(local) if (1..function.parameters).contains(&local.0) => {
                        Given::Parameter(local.0 - 1)
                    }
                    _ => return None,
                };
                if *without_site(object) != Expression::Local(Local(0)) || class.is_some_and(|class| class != *of) {
                    return None;
                }
                class = Some(*of);
                fields.insert(*field, given);
            }
            _ => return None,
        }
    }

    class.map(|class| Setter { class, fields })
}

struct Calls {
    functions: Vec<Function>,
    openers: Vec<bool>,
    setters: Vec<Option<Setter>>,
    /// The function that does what two do one after the other, where the first makes what the second opens.
    both: BTreeMap<(usize, usize), Option<FunctionId>>,
}

impl Change for Calls {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let Expression::Call(opener, given) = found else {
            return false;
        };
        if self.openers.get(opener.0) != Some(&true) {
            return false;
        }
        let [made] = given.as_slice() else {
            return false;
        };
        let Expression::Call(maker, given) = without_site(made) else {
            return false;
        };
        let Some(both) = self.both(maker.0, opener.0) else {
            return false;
        };
        let mut given = given.clone();
        for given in &mut given {
            walk::expression(given, self);
        }
        *found = Expression::Call(both, given);

        true
    }
}

impl Calls {
    fn both(&mut self, maker: usize, opener: usize) -> Option<FunctionId> {
        if let Some(known) = self.both.get(&(maker, opener)) {
            return *known;
        }
        let made = self.write(maker, opener);
        let id = made.map(|made| {
            self.functions.push(made);

            FunctionId(self.functions.len() - 1)
        });
        self.both.insert((maker, opener), id);

        id
    }

    fn write(&self, maker: usize, opener: usize) -> Option<Function> {
        let (first, opens) = (self.functions.get(maker)?, &self.functions[opener]);
        // The body of a function that is being changed is away.
        let [Statement::Return(Some(value))] = opens.body.as_slice() else {
            return None;
        };
        if first.asynchronous || first.yields.is_some() || first.body.is_empty() || is_guarded(first) {
            return None;
        }
        let mut both = first.clone();
        both.returns = opens.returns;
        let mut opening =
            Opening { calls: self, opener, value, opens, locals: &mut both.locals, made: 0, fails: false };
        opening.statements(&mut both.body);
        let Opening { made, fails, .. } = opening;

        (!fails && (1..=MOST_MADE).contains(&made)).then_some(both)
    }
}

/// Whether the function goes on after something it runs throws, or says which line it runs.
fn is_guarded(function: &Function) -> bool {
    let mut guarded = false;
    each_in(&function.body, &mut |node| {
        guarded |= match node {
            super::borrow::Node::Statement(Statement::Try { catches, finally, .. }) => {
                !catches.is_empty() || runs_code(finally)
            }
            super::borrow::Node::Statement(Statement::Line(_))
            | super::borrow::Node::Expression(Expression::Leave(..)) => true,
            _ => false,
        };
    });

    guarded
}

/// Has each `return` of a function open what it gives.
struct Opening<'function> {
    calls: &'function Calls,
    opener: usize,
    /// What the function that opens the object gives.
    value: &'function Expression,
    opens: &'function Function,
    locals: &'function mut Vec<Type>,
    /// How many objects are not made.
    made: usize,
    fails: bool,
}

impl Opening<'_> {
    fn statements(&mut self, statements: &mut [Statement]) {
        for statement in statements {
            match statement {
                Statement::Return(Some(value)) => self.open(value),
                Statement::If { then, otherwise, .. } => {
                    self.statements(then);
                    self.statements(otherwise);
                }
                Statement::Loop { body, .. } | Statement::ForEach { body, .. } => self.statements(body),
                Statement::Try { body, .. } => self.statements(body),
                _ => {}
            }
        }
    }

    fn open(&mut self, value: &mut Expression) {
        match value {
            Expression::At(_, value) | Expression::Then(_, value) => self.open(value),
            Expression::Conditional(_, then, otherwise) => {
                self.open(then);
                self.open(otherwise);
            }
            Expression::Throw(_, kind) => match self.opens.returns {
                Some(returns) => *kind = returns,
                None => self.fails = true,
            },
            Expression::New(class, constructor, given) => {
                let known = self.calls.setters.get(constructor.0).and_then(Option::as_ref);
                match known.filter(|setter| setter.class == *class) {
                    Some(setter) => match self.opened(setter, given) {
                        Some(opened) => {
                            *value = opened;
                            self.made += 1;
                        }
                        None => self.fails = true,
                    },
                    None => self.call(value),
                }
            }
            value => self.call(value),
        }
    }

    fn call(&self, value: &mut Expression) {
        let mut made = std::mem::replace(value, Expression::Bool(false));
        // Most runs make no object, so they do no more than read a text they are given. What makes one may keep it.
        if let Expression::Call(_, given) = &mut made {
            for given in given {
                if let Expression::Local(local) = without_site(given)
                    && self.locals[local.0] == Type::Text
                {
                    *given = Expression::Runtime("sharp_text_kept", Type::Text, vec![Expression::Local(*local)]);
                }
            }
        }
        *value = Expression::Call(FunctionId(self.opener), vec![made]);
    }

    /// What the function gives for a new object that the constructor sets the fields of, where it needs no object.
    fn opened(&mut self, setter: &Setter, given: &[Expression]) -> Option<Expression> {
        let mut sets = Vec::new();
        let mut parts = Vec::with_capacity(given.len());
        let kinds: BTreeMap<usize, Type> = self.kinds_of(setter)?;
        for (at, given) in given.iter().enumerate() {
            let part = match without_site(given) {
                part @ (Expression::Int(_) | Expression::Bool(_) | Expression::Float(_)) => part.clone(),
                _ => {
                    let held = self.local(*kinds.get(&at)?);
                    sets.push(Expression::Assign(held, Box::new(given.clone())));

                    Expression::Local(held)
                }
            };
            parts.push(part);
        }
        let mut fields = BTreeMap::new();
        for (field, given) in &setter.fields {
            let value = match given {
                Given::Int(number) => Expression::Int(*number),
                Given::Parameter(at) => parts.get(*at)?.clone(),
            };
            fields.insert(*field, value);
        }
        let first = self.locals.len();
        self.locals.extend(&self.opens.locals);
        let mut value = self.value.clone();
        walk::expression(&mut value, &mut Moved(first));
        let mut known = Known { object: vec![Local(first)], class: setter.class, fields };
        walk::expression(&mut value, &mut known);
        let mut names = false;
        each(&value, &mut |node| each_named(node, &mut |local| names |= known.object.contains(&local)));
        if names {
            return None;
        }

        Some(sets.into_iter().rev().fold(value, |value, set| Expression::Then(Box::new(set), Box::new(value))))
    }

    /// The type of each value that the constructor takes, where a field holds it.
    fn kinds_of(&self, setter: &Setter) -> Option<BTreeMap<usize, Type>> {
        let constructor = self
            .calls
            .setters
            .iter()
            .position(|other| other.as_ref().is_some_and(|other| std::ptr::eq(other, setter)))?;
        let taken = self.calls.functions[constructor].locals.iter().skip(1);

        Some(taken.copied().enumerate().collect())
    }

    fn local(&mut self, kind: Type) -> Local {
        self.locals.push(kind);

        Local(self.locals.len() - 1)
    }
}

/// Moves each local this many places on.
struct Moved(usize);

impl Change for Moved {
    fn local(&mut self, local: &mut Local) {
        local.0 += self.0;
    }
}

/// Puts what the fields of one object hold in place of each read of them, and leaves out what is never run then.
struct Known {
    /// The locals that hold the object.
    object: Vec<Local>,
    class: ClassId,
    fields: BTreeMap<usize, Expression>,
}

impl Known {
    fn is_object(&self, value: &Expression) -> bool {
        matches!(without_site(value), Expression::Local(local) if self.object.contains(local))
    }

    /// Takes what runs first apart from a condition that holds after it.
    fn holds(condition: &Expression) -> Option<(Option<Expression>, bool)> {
        match without_site(condition) {
            Expression::Bool(holds) => Some((None, *holds)),
            Expression::Then(first, holds) => match without_site(holds) {
                Expression::Bool(holds) => Some((Some(first.as_ref().clone()), *holds)),
                _ => None,
            },
            _ => None,
        }
    }
}

fn after(first: Option<Expression>, value: Expression) -> Expression {
    match first {
        Some(first) => Expression::Then(Box::new(first), Box::new(value)),
        None => value,
    }
}

impl Change for Known {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        match found {
            Expression::Field(object, class, field) if self.is_object(object) => {
                // The fields of another class are read where a test of this one says that the object is of that.
                if let Some(value) = self.fields.get(field)
                    && (*class == self.class || matches!(value, Expression::Int(_)))
                {
                    *found = value.clone();
                }

                true
            }
            Expression::Then(first, value) => {
                if let Expression::Assign(local, held) = without_site(first)
                    && self.is_object(held)
                {
                    self.object.push(*local);
                    let mut value = value.as_ref().clone();
                    walk::expression(&mut value, self);
                    *found = value;

                    return true;
                }
                walk::expression(first, self);
                walk::expression(value, self);

                true
            }
            Expression::And(one, other) => {
                walk::expression(one, self);
                if let Some((first, holds)) = Self::holds(one) {
                    let value = if holds {
                        walk::expression(other, self);

                        other.as_ref().clone()
                    } else {
                        Expression::Bool(false)
                    };
                    *found = after(first, value);
                } else {
                    walk::expression(other, self);
                }

                true
            }
            Expression::Conditional(condition, then, otherwise) => {
                walk::expression(condition, self);
                if let Some((first, holds)) = Self::holds(condition) {
                    let side = if holds { then } else { otherwise };
                    walk::expression(side, self);
                    *found = after(first, side.as_ref().clone());
                } else {
                    walk::expression(then, self);
                    walk::expression(otherwise, self);
                }

                true
            }
            Expression::Binary(Binary::Equal, Type::Int, one, other) => {
                walk::expression(one, self);
                walk::expression(other, self);
                if let (Expression::Int(one), Expression::Int(other)) = (without_site(one), without_site(other)) {
                    *found = Expression::Bool(one == other);
                }

                true
            }
            _ => false,
        }
    }
}
