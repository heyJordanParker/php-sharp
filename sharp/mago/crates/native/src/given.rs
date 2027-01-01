//! A function that calls a function value it is given, once for each lambda it is given.
//!
//! `list.any(…)` is one function for every place that calls it, so its loop calls the lambda through the value. Where a
//! place gives a lambda that is written there, the call goes to a copy of the function that is given no other. LLVM
//! then writes the lambda's body into the loop, as Rust does for a closure a generic function takes. A lambda that
//! keeps such a value and calls it is copied too, so `list.all(…)`, which asks `any` with a lambda of its own, is one
//! loop as well.

use mago_hash::HashMap;
use mago_hash::HashSet;

use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each_in;
use crate::walk::parts;

/// The slot of a function value's one function.
const FUNCTION: usize = 0;

/// The object a lambda's function runs on, which holds what the lambda keeps.
const LAMBDA: Local = Local(0);

/// How large a function is copied, in expressions, how deep copies call copies, and how many there are.
const COPIED: usize = 600;
const DEEP: usize = 6;
const COPIES: usize = 4096;

/// Where a function has a function value from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum From {
    Parameter(usize),
    /// The field of the lambda that the function is of.
    Kept(usize),
}

/// The lambda each function value of a copy is of.
type Lambdas = Vec<(From, usize)>;

struct Gives {
    classes: Vec<Class>,
    functions: Vec<Function>,
    /// Each function as it was given, which a copy starts from: a body that already calls the copies for one lambda
    /// would keep calling them in a copy for another.
    written: Vec<Function>,
    /// The function values each function calls, itself or through what it calls.
    calls: Vec<HashSet<From>>,
    /// Where the locals of each function have their function values from.
    names: Vec<HashMap<Local, From>>,
    /// How many copies lead to each function.
    depth: Vec<usize>,
    copies: HashMap<(usize, Lambdas), usize>,
    /// The copies of lambdas, by the lambda and what it keeps.
    lambdas: HashMap<(usize, Lambdas), usize>,
}

pub(crate) fn give(program: &mut Program) {
    let classes = std::mem::take(&mut program.classes);
    let functions = std::mem::take(&mut program.functions);
    let mut owners = vec![None; functions.len()];
    for (class, held) in classes.iter().enumerate() {
        if let Some(function) = function_of(held) {
            owners[function.0] = Some(class);
        }
    }
    let names: Vec<_> = functions.iter().zip(&owners).map(|(function, owner)| names(function, *owner)).collect();
    let mut gives = Gives {
        calls: calls(&classes, &functions, &names),
        names,
        depth: vec![0; functions.len()],
        classes,
        written: functions.clone(),
        functions,
        copies: HashMap::default(),
        lambdas: HashMap::default(),
    };
    for index in 0..gives.functions.len() {
        gives.function(index, &Vec::new());
    }
    program.classes = gives.classes;
    program.functions = gives.functions;
}

impl Gives {
    fn function(&mut self, index: usize, known: &Lambdas) {
        if self.depth[index] >= DEEP {
            return;
        }
        let mut body = std::mem::take(&mut self.functions[index].body);
        self.statements(&mut body, index, known);
        self.functions[index].body = body;
    }

    fn statements(&mut self, statements: &mut [Statement], of: usize, known: &Lambdas) {
        for statement in statements {
            parts(statement, &mut |child| self.child(child, of, known));
        }
    }

    fn child(&mut self, child: Child<'_>, of: usize, known: &Lambdas) {
        match child {
            Child::Expression(expression) => {
                children(expression, &mut |child| self.child(child, of, known));
                self.expression(expression, of, known);
            }
            Child::Place(Place::Field(object, ..)) => self.child(Child::Expression(object), of, known),
            Child::Place(Place::Element(outer, index)) => {
                self.child(Child::Place(outer), of, known);
                self.child(Child::Expression(index), of, known);
            }
            Child::Place(Place::Local(_)) => {}
            Child::Statement(statement) => self.statements(std::slice::from_mut(statement), of, known),
            Child::Statements(statements) => self.statements(statements, of, known),
        }
    }

    fn expression(&mut self, expression: &mut Expression, of: usize, known: &Lambdas) {
        match expression {
            Expression::Call(function, arguments) => {
                let given = |at: usize| arguments.get(at).and_then(|value| self.lambda(value, of, known));
                let lambdas = self.given(function.0, &given);
                *function = self.copy(function.0, lambdas, of);
            }
            Expression::Invoke(FUNCTION, returns, values) => {
                let Some(function) = values
                    .first()
                    .and_then(|value| self.lambda(value, of, known))
                    .and_then(|class| function_of(&self.classes[class]))
                else {
                    return;
                };
                let called = &self.functions[function.0];
                if called.returns == *returns
                    && called.parameters == values.len()
                    && !called.asynchronous
                    && called.yields.is_none()
                {
                    *expression = Expression::Call(function, std::mem::take(values));
                }
            }
            Expression::Sorted(function, _, _, by) => {
                let given = |at: usize| (at == 0).then(|| self.lambda(by, of, known)).flatten();
                let lambdas = self.given(function.0, &given);
                *function = self.copy(function.0, lambdas, of);
            }
            Expression::Initialize(object, class, values) if **object == Expression::Allocate(*class) => {
                let Some(function) = function_of(&self.classes[class.0]) else {
                    return;
                };
                let mut lambdas: Lambdas = values
                    .iter()
                    .filter(|(field, _)| self.calls[function.0].contains(&From::Kept(*field)))
                    .filter_map(|(field, value)| Some((From::Kept(*field), self.lambda(value, of, known)?)))
                    .collect();
                lambdas.sort_unstable();
                let copy = ClassId(self.copy_lambda(class.0, function.0, lambdas, of));
                **object = Expression::Allocate(copy);
                *class = copy;
            }
            _ => {}
        }
    }

    /// The lambda of each function value the function calls, where the place that calls it gives one it knows.
    fn given(&self, function: usize, lambda: &dyn Fn(usize) -> Option<usize>) -> Lambdas {
        let mut lambdas: Lambdas = self.calls[function]
            .iter()
            .filter_map(|from| match from {
                From::Parameter(at) => Some((*from, lambda(*at)?)),
                From::Kept(_) => None,
            })
            .collect();
        lambdas.sort_unstable();

        lambdas
    }

    /// The class of the lambda the value is of.
    fn lambda(&self, value: &Expression, of: usize, known: &Lambdas) -> Option<usize> {
        match value {
            Expression::At(_, value) | Expression::Initialize(value, ..) => self.lambda(value, of, known),
            Expression::Allocate(class) => function_of(&self.classes[class.0]).map(|_| class.0),
            _ => {
                let from = from(value, &self.names[of])?;

                known.iter().find(|(at, _)| *at == from).map(|(_, class)| *class)
            }
        }
    }

    fn copy(&mut self, function: usize, lambdas: Lambdas, of: usize) -> FunctionId {
        let is_large = |function: &Function| {
            let mut size = 0;
            each_in(&function.body, &mut |_| size += 1);

            size > COPIED
        };
        let key = (function, lambdas);
        if let Some(copy) = self.copies.get(&key) {
            return FunctionId(*copy);
        }
        if key.1.is_empty() || self.copies.len() >= COPIES || is_large(&self.written[function]) {
            return FunctionId(function);
        }
        let copy = self.add(self.written[function].clone(), function, of);
        let lambdas = key.1.clone();
        self.copies.insert(key, copy);
        self.function(copy, &lambdas);

        FunctionId(copy)
    }

    fn copy_lambda(&mut self, class: usize, function: usize, lambdas: Lambdas, of: usize) -> usize {
        let key = (class, lambdas);
        if let Some(copy) = self.lambdas.get(&key) {
            return *copy;
        }
        if key.1.is_empty() || self.lambdas.len() >= COPIES {
            return class;
        }
        let to = self.classes.len();
        let mut body = self.written[function].clone();
        for statement in &mut body.body {
            parts(statement, &mut |child| renamed(child, ClassId(class), ClassId(to)));
        }
        let body = self.add(body, function, of);
        let mut copy = self.classes[class].clone();
        copy.name.extend_from_slice(format!("${to}").as_bytes());
        copy.methods[FUNCTION] = Some(FunctionId(body));
        self.classes.push(copy);
        let lambdas = key.1.clone();
        self.lambdas.insert(key, to);
        self.function(body, &lambdas);

        to
    }

    /// Adds a copy of the function, which the function `by` calls.
    fn add(&mut self, function: Function, of: usize, by: usize) -> usize {
        self.functions.push(function);
        self.calls.push(self.calls[of].clone());
        self.names.push(self.names[of].clone());
        self.depth.push(self.depth[by] + 1);

        self.functions.len() - 1
    }
}

fn function_of(class: &Class) -> Option<FunctionId> {
    class.methods.get(FUNCTION).copied().flatten()
}

/// The parameters that hold function values, and the locals that hold what a lambda keeps, where nothing else is
/// written to them.
fn names(function: &Function, lambda: Option<usize>) -> HashMap<Local, From> {
    let is_value = |local: usize| matches!(function.locals.get(local), Some(Type::Function(_)));
    let mut names: HashMap<Local, From> = (0..function.parameters)
        .filter(|local| is_value(*local))
        .map(|local| (Local(local), From::Parameter(local)))
        .collect();
    if lambda.is_none() && names.is_empty() {
        return names;
    }
    let mut written: HashSet<Local> = HashSet::default();
    each_in(&function.body, &mut |node| match node {
        Node::Statement(Statement::Set(local, value)) if is_value(local.0) => {
            let kept = match value {
                Expression::Field(object, class, field)
                    if **object == Expression::Local(LAMBDA) && Some(class.0) == lambda =>
                {
                    Some(From::Kept(*field))
                }
                _ => None,
            };
            if let Some(kept) = kept.filter(|_| !names.contains_key(local)) {
                names.insert(*local, kept);
            } else {
                written.insert(*local);
            }
        }
        Node::Expression(Expression::Assign(local, _) | Expression::Replace(local, _) | Expression::Address(local)) => {
            written.insert(*local);
        }
        _ => {}
    });
    names.retain(|local, _| !written.contains(local));

    names
}

/// Where the value is from, where it is one a function was given.
fn from(value: &Expression, names: &HashMap<Local, From>) -> Option<From> {
    match value {
        Expression::At(_, value) => from(value, names),
        Expression::Local(local) => names.get(local).copied(),
        _ => None,
    }
}

/// The function values each function calls, itself or by giving them to one that does.
fn calls(classes: &[Class], functions: &[Function], names: &[HashMap<Local, From>]) -> Vec<HashSet<From>> {
    let mut calls: Vec<HashSet<From>> = vec![HashSet::default(); functions.len()];
    loop {
        let mut changed = false;
        for (index, function) in functions.iter().enumerate().filter(|(index, _)| !names[*index].is_empty()) {
            let mut found = Vec::new();
            each_in(&function.body, &mut |node| {
                let Node::Expression(expression) = node else {
                    return;
                };
                let mut add = |value: &Expression| found.extend(from(value, &names[index]));
                match expression {
                    Expression::Invoke(FUNCTION, _, values) => values.first().into_iter().for_each(add),
                    Expression::Call(to, arguments) => {
                        for (at, argument) in arguments.iter().enumerate() {
                            if calls[to.0].contains(&From::Parameter(at)) {
                                add(argument);
                            }
                        }
                    }
                    Expression::Sorted(to, _, _, by) if calls[to.0].contains(&From::Parameter(0)) => add(by),
                    Expression::Initialize(_, class, values) => {
                        let Some(to) = function_of(&classes[class.0]) else {
                            return;
                        };
                        for (field, value) in values {
                            if calls[to.0].contains(&From::Kept(*field)) {
                                add(value);
                            }
                        }
                    }
                    _ => {}
                }
            });
            for from in found {
                changed |= calls[index].insert(from);
            }
        }
        if !changed {
            return calls;
        }
    }
}

/// Has the code of a lambda's copy read what the copy keeps.
fn renamed(child: Child<'_>, from: ClassId, to: ClassId) {
    match child {
        Child::Expression(expression) => {
            if let Expression::Field(_, class, _) | Expression::SetField(_, class, ..) = expression
                && *class == from
            {
                *class = to;
            }
            children(expression, &mut |child| renamed(child, from, to));
        }
        Child::Place(Place::Field(object, class, _)) => {
            if *class == from {
                *class = to;
            }
            renamed(Child::Expression(object), from, to);
        }
        Child::Place(Place::Element(outer, index)) => {
            renamed(Child::Place(outer), from, to);
            renamed(Child::Expression(index), from, to);
        }
        Child::Place(Place::Local(_)) => {}
        Child::Statement(statement) => parts(statement, &mut |child| renamed(child, from, to)),
        Child::Statements(statements) => {
            for statement in statements {
                parts(statement, &mut |child| renamed(child, from, to));
            }
        }
    }
}
