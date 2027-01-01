//! Reads a part of a list where the list is, where the code only counts the part and reads its elements by index.
//!
//! `readings.windowed(8).map((List<int> window) => window.sumOf(…))` makes a list for each window, whose elements are
//! those of `readings`. So a local that holds such a part holds where it starts and how many elements it has, as a
//! slice does in Rust. A function that is given one, and only reads it too, has a copy that takes the whole list with
//! those two numbers.

use mago_hash::HashMap;
use mago_hash::HashSet;

use crate::llvm::borrow::changed_by;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::paused::renamed;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::blocks;
use crate::walk::children;
use crate::walk::each_child;
use crate::walk::each_in;
use crate::walk::parts;

/// How the names of the runtime's functions that make a part of a list start.
const SLICE: &str = "sharp_list_slice_";

/// The start of a part, and how many elements it has, by the local that held it.
type Slices = HashMap<Local, (Local, Local)>;

struct Reads {
    functions: Vec<Function>,
    /// The parameters of each function that hold a list it only reads.
    read: Vec<HashSet<usize>>,
    /// The copy of a function that takes the parameter as a part of a list.
    copies: HashMap<(usize, usize), usize>,
}

pub(crate) fn slice(program: &mut Program) {
    let is_cut = |function: &Function| {
        let mut cuts = false;
        each_in(&function.body, &mut |node| {
            cuts |= matches!(node, Node::Expression(value) if cut_here(value).is_some())
        });

        cuts
    };
    if !program.functions.iter().any(is_cut) {
        return;
    }
    let functions = std::mem::take(&mut program.functions);
    let mut reads = Reads { read: only_read(&functions), functions, copies: HashMap::default() };
    let mut index = 0;
    while index < reads.functions.len() {
        if is_cut(&reads.functions[index]) {
            let mut function = reads.functions[index].clone();
            let mut named = HashMap::default();
            count(&function.body, &mut named);
            reads.block(&mut function.body, &mut function.locals, &named);
            for statement in &mut function.body {
                parts(statement, &mut |child| reads.given(child));
            }
            reads.functions[index] = function;
        }
        index += 1;
    }
    program.functions = reads.functions;
}

/// The list, the start and the length of the part of a list that the expression makes, where a local holds the list.
fn cut(value: &Expression) -> Option<(Local, &Expression, &Expression)> {
    cut_here(bare(value))
}

fn cut_here(value: &Expression) -> Option<(Local, &Expression, &Expression)> {
    let (Expression::Given(symbol, _, taken) | Expression::Runtime(symbol, _, taken)) = value else {
        return None;
    };
    let [list, start, length] = taken.as_slice() else {
        return None;
    };
    let Expression::Local(list) = bare(list) else {
        return None;
    };

    symbol.starts_with(SLICE).then_some((*list, start, length))
}

/// How often the statements read each local.
fn count(statements: &[Statement], named: &mut HashMap<Local, usize>) {
    each_in(statements, &mut |node| {
        if let Node::Expression(Expression::Local(local)) = node {
            *named.entry(*local).or_default() += 1;
        }
    });
}

fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}

fn holds(expression: &Expression, local: Local) -> bool {
    *bare(expression) == Expression::Local(local)
}

/// The parameters of each function that hold a list it only counts, reads by index, or gives to one that does.
fn only_read(functions: &[Function]) -> Vec<HashSet<usize>> {
    let lists = |function: &Function| {
        (0..function.parameters)
            .filter(|&at| matches!(function.locals[at], Type::List(_)))
            .filter(|_| !function.asynchronous && function.yields.is_none())
            .collect()
    };
    let mut read: Vec<HashSet<usize>> = functions.iter().map(lists).collect();
    loop {
        let mut changed = false;
        for (index, function) in functions.iter().enumerate() {
            let kept = read[index].iter().copied().filter(|&at| is_only_read(&function.body, Local(at), &read));
            let kept: HashSet<usize> = kept.collect();
            changed |= kept.len() < read[index].len();
            read[index] = kept;
        }
        if !changed {
            return read;
        }
    }
}

/// Whether the statements only count the list of the local, read it by index, or give it to a function that does.
fn is_only_read(statements: &[Statement], local: Local, read: &[HashSet<usize>]) -> bool {
    let (mut all, mut plain, mut is_changed) = (0, 0, false);
    each_in(statements, &mut |node| {
        changed_by(node, &mut |changed| is_changed |= changed == local);
        let Node::Expression(expression) = node else {
            return;
        };
        if let Some((list, ..)) = cut_here(expression) {
            plain += usize::from(list == local);
        }
        match expression {
            Expression::Local(found) => all += usize::from(*found == local),
            Expression::Count(list) | Expression::Index(list, ..) => plain += usize::from(holds(list, local)),
            Expression::Call(function, arguments) => {
                let given = |(at, value): &(usize, &Expression)| holds(value, local) && read[function.0].contains(at);
                plain += arguments.iter().enumerate().filter(given).count();
            }
            _ => {}
        }
    });

    !is_changed && all == plain
}

/// Whether the statements leave the list of the local as it is.
fn leaves(statements: &[Statement], local: Local) -> bool {
    let mut is_changed = false;
    each_in(statements, &mut |node| changed_by(node, &mut |changed| is_changed |= changed == local));

    !is_changed
}

impl Reads {
    /// Has each local that holds a part of a list hold where that starts and ends, where the statements after it are the
    /// only ones that read it.
    fn block(&mut self, statements: &mut Vec<Statement>, locals: &mut Vec<Type>, named: &HashMap<Local, usize>) {
        let mut at = 0;
        while at < statements.len() {
            if let Some((held, list, start, length)) = self.part(statements, at, named) {
                let from = locals.len();
                locals.extend([Type::Int, Type::Int]);
                let (first, count) = (Local(from), Local(from + 1));
                let slices = Slices::from_iter([(held, (first, count))]);
                for statement in &mut statements[at + 1..] {
                    parts(statement, &mut |child| self.sliced(child, list, &slices));
                }
                statements.splice(at..=at, [Statement::Set(first, start), Statement::Set(count, length)]);
                at += 2;
                continue;
            }
            blocks(&mut statements[at], &mut |statements| self.block(statements, locals, named));
            at += 1;
        }
    }

    /// The local that the statement gives a part of a list, with the list, the start and the length.
    fn part(
        &self,
        statements: &[Statement],
        at: usize,
        named: &HashMap<Local, usize>,
    ) -> Option<(Local, Local, Expression, Expression)> {
        let Statement::Set(held, value) = &statements[at] else {
            return None;
        };
        let (list, start, length) = cut(value)?;
        let rest = &statements[at + 1..];
        let mut after = HashMap::default();
        count(rest, &mut after);
        let is_read_here = after.get(held) == named.get(held);

        (*held != list && is_read_here && leaves(rest, list) && is_only_read(rest, *held, &self.read))
            .then(|| (*held, list, start.clone(), length.clone()))
    }

    /// Reads the list itself where the code reads the part the local held.
    fn sliced(&mut self, child: Child<'_>, list: Local, slices: &Slices) {
        let of = |expression: &Expression| match bare(expression) {
            Expression::Local(local) => slices.get(local).copied(),
            _ => None,
        };
        let read = |local: Local| Box::new(Expression::Local(local));
        match child {
            Child::Expression(expression) => {
                match expression {
                    Expression::Given(symbol, _, taken) | Expression::Runtime(symbol, _, taken)
                        if symbol.starts_with(SLICE)
                            && let Some((first, _)) = of(&taken[0]) =>
                    {
                        let start = std::mem::replace(&mut taken[1], Expression::Int(0));
                        taken[1] = Expression::Binary(Binary::Add, Type::Int, read(first), Box::new(start));
                        taken[0] = Expression::Local(list);
                    }
                    Expression::Count(held) if let Some((_, count)) = of(held) => {
                        *expression = *read(count);
                        return;
                    }
                    Expression::Index(held, index, _) if let Some((first, count)) = of(held) => {
                        let place = std::mem::replace(&mut **index, Expression::Int(0));
                        **index = Expression::Within(Box::new(place), read(first), read(count));
                        **held = Expression::Local(list);
                    }
                    Expression::Call(function, arguments) => {
                        let mut added = Vec::new();
                        for (at, argument) in arguments.iter_mut().enumerate() {
                            if let Some((first, count)) = of(argument) {
                                *function = self.copy(*function, at);
                                *argument = Expression::Local(list);
                                added.extend([*read(first), *read(count)]);
                            }
                        }
                        arguments.append(&mut added);
                    }
                    _ => {}
                }
                children(expression, &mut |child| self.sliced(child, list, slices));
            }
            Child::Statement(statement) => parts(statement, &mut |child| self.sliced(child, list, slices)),
            Child::Statements(statements) => {
                for statement in statements {
                    parts(statement, &mut |child| self.sliced(child, list, slices));
                }
            }
            Child::Place(place) => each_child(Child::Place(place), &mut |expression| {
                self.sliced(Child::Expression(expression), list, slices);
            }),
        }
    }

    /// Gives a function that only reads a list the list itself, where the code gives it a part.
    fn given(&mut self, child: Child<'_>) {
        each_child(child, &mut |expression| {
            if let Expression::Call(function, arguments) = expression {
                let mut added = Vec::new();
                for at in 0..arguments.len() {
                    let Some((list, start, length)) = cut(&arguments[at]) else {
                        continue;
                    };
                    let is_still = arguments.iter().all(|argument| is_plain(argument) || cut(argument).is_some());
                    if !self.read[function.0].contains(&at) || !is_still {
                        continue;
                    }
                    added.extend([start.clone(), length.clone()]);
                    arguments[at] = Expression::Local(list);
                    *function = self.copy(*function, at);
                }
                arguments.append(&mut added);
            }
            children(expression, &mut |child| self.given(child));
        });
    }

    /// The copy of the function whose parameter is a part of the list it is given, which its two last ones say.
    fn copy(&mut self, function: FunctionId, parameter: usize) -> FunctionId {
        let key = (function.0, parameter);
        if let Some(copy) = self.copies.get(&key) {
            return FunctionId(*copy);
        }
        let mut copy = self.functions[function.0].clone();
        let (own, more) = (copy.parameters, 2);
        let name = |local: Local| if local.0 < own { local } else { Local(local.0 + more) };
        for statement in &mut copy.body {
            renamed(Child::Statement(statement), &name);
        }
        copy.locals.splice(own..own, [Type::Int, Type::Int]);
        copy.parameters += more;
        let to = self.functions.len();
        self.copies.insert(key, to);
        let mut body = std::mem::take(&mut copy.body);
        self.functions.push(copy);
        let mut read = self.read[function.0].clone();
        read.remove(&parameter);
        self.read.push(read);
        let list = Local(parameter);
        let slices = Slices::from_iter([(list, (Local(own), Local(own + 1)))]);
        for statement in &mut body {
            parts(statement, &mut |child| self.sliced(child, list, &slices));
        }
        self.functions[to].body = body;

        FunctionId(to)
    }
}

/// Whether working the argument out changes nothing.
fn is_plain(argument: &Expression) -> bool {
    match argument {
        Expression::At(_, value) | Expression::Field(value, ..) | Expression::Count(value) => is_plain(value),
        Expression::Binary(_, _, one, other) => is_plain(one) && is_plain(other),
        Expression::Initialize(object, _, values) => {
            is_plain(object) && values.iter().all(|(_, value)| is_plain(value))
        }
        Expression::Local(_)
        | Expression::Int(_)
        | Expression::Float(_)
        | Expression::Bool(_)
        | Expression::Text(_)
        | Expression::Allocate(_) => true,
        _ => false,
    }
}
