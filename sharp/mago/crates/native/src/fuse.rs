//! Runs a chain of calls such as `orders.filter(…).map(…).sumOf(…)` as one loop, with no `List` in between.
//!
//! Each call of the chain is a loop that reads a `List` from its first element to its last, and all but the last add to
//! a `List` that only the next one reads. So the next one's turn can stand where the element is added, as
//! deforestation does in Haskell (Wadler 1990). Nobody can tell where no function of the chain writes or shows
//! anything, which is what [`Effect`] finds out.
//!
//! A function of the chain can throw. Then the chain is run again as it is written, so the throw is the one that comes
//! first there.

mod groups;
mod matches;
pub(crate) mod pieces;

use mago_hash::HashMap;
use mago_hash::HashSet;

use crate::llvm::borrow::changed_by;
use crate::mir::Binary;
use crate::mir::Catch;
use crate::mir::Class;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::blocks;
use crate::walk::children;
use crate::walk::each_in;
use crate::walk::parts;

/// How deep calls of functions that go over lists are looked through.
const DEEP: usize = 4;

/// The list a walk reads.
const LIST: Local = Local(0);

/// What a function does besides giving its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Effect {
    None,
    Throws,
    /// It may write or show something, or not end.
    Other,
}

/// Fuses the chains in every function of the program.
pub(crate) fn fuse(program: &mut Program) {
    // The number of an object says how many were made before it.
    if program.classes.iter().any(|class| class.numbered || class.destructs) {
        return;
    }
    let mut chains = Chains {
        effects: HashMap::default(),
        classes: std::mem::take(&mut program.classes),
        functions: std::mem::take(&mut program.functions),
        loops: HashMap::default(),
        within: 0,
        texts: [None; 2],
        backward: None,
        pieces: HashMap::default(),
        matches: HashMap::default(),
    };
    let changing = fields_written(&chains.functions);
    for index in 0..chains.functions.len() {
        let mut body = std::mem::take(&mut chains.functions[index].body);
        chains.statements(&mut body);
        let mut locals = std::mem::take(&mut chains.functions[index].locals);
        let mut uses = vec![0; locals.len()];
        each_in(&body, &mut |node| {
            if let Node::Expression(Expression::Local(local)) = node {
                uses[local.0] += 1;
            }
        });
        if !chains.functions[index].asynchronous && chains.functions[index].yields.is_none() {
            chains.loops_over(&mut body, &mut locals, &uses, &changing);
        }
        chains.functions[index].locals = locals;
        chains.functions[index].body = body;
    }
    program.classes = chains.classes;
    program.functions = chains.functions;
    program.functions.iter_mut().for_each(drop_counters);
}

/// Takes out each local that only counts the turns that reach it, as the index of a list that a chain no longer makes.
fn drop_counters(function: &mut Function) {
    let mut others = vec![0isize; function.locals.len()];
    each_in(&function.body, &mut |node| match node {
        Node::Expression(Expression::Local(local)) => others[local.0] += 1,
        Node::Statement(Statement::Set(local, value)) if *value == next(*local) => others[local.0] -= 1,
        Node::Statement(Statement::Set(local, value)) if *value != Expression::Int(0) => others[local.0] += 1,
        Node::Statement(Statement::Set(..)) => {}
        node => changed_by(node, &mut |local| others[local.0] += 1),
    });
    let is_counter = |local: &Local| local.0 >= function.parameters && others[local.0] == 0;
    drop_sets(&mut function.body, &|statement| {
        matches!(statement, Statement::Set(local, value) if is_counter(local) && function.locals[local.0] == Type::Int
            && (*value == next(*local) || *value == Expression::Int(0)))
    });
}

fn drop_sets(statements: &mut Vec<Statement>, drops: &dyn Fn(&Statement) -> bool) {
    statements.retain(|statement| !drops(statement));
    for statement in statements {
        blocks(statement, &mut |statements| drop_sets(statements, drops));
    }
}

/// Whether each function of the classes' `==` and `hash()` only works its result out from what it is given.
pub(crate) fn plain_keys(program: &mut Program) -> Vec<bool> {
    let mut chains = Chains {
        effects: HashMap::default(),
        classes: std::mem::take(&mut program.classes),
        functions: std::mem::take(&mut program.functions),
        loops: HashMap::default(),
        within: 0,
        texts: [None; 2],
        backward: None,
        pieces: HashMap::default(),
        matches: HashMap::default(),
    };
    let mut plain = Vec::with_capacity(chains.classes.len());
    for class in 0..chains.classes.len() {
        plain.push(chains.classes[class].keyed.is_some_and(|(equals, hash)| {
            chains.effect(equals, false).max(chains.effect(hash, false)) == Effect::None
        }));
    }
    program.classes = chains.classes;
    program.functions = chains.functions;

    plain
}

struct Chains {
    classes: Vec<Class>,
    functions: Vec<Function>,
    effects: HashMap<usize, Effect>,
    /// How many functions that go over a list are being looked through, each called by the one before it.
    within: usize,
    /// The one loop of each function that runs it, and the chain as it is written where that throws.
    loops: HashMap<usize, usize>,
    /// The walks that join the texts of a list, with nothing between them and with a text.
    texts: [Option<FunctionId>; 2],
    /// The function that gives the characters of a text, the last one first.
    backward: Option<FunctionId>,
    /// The loops that cut a text into pieces, as the function they stand for does.
    pieces: HashMap<(usize, pieces::End), usize>,
    /// The loops over the matches of a pattern, by the function they stand for.
    matches: HashMap<usize, usize>,
}

impl Chains {
    fn statements(&mut self, statements: &mut [Statement]) {
        for statement in statements {
            parts(statement, &mut |child| self.child(child));
        }
    }

    fn child(&mut self, child: Child<'_>) {
        match child {
            Child::Expression(expression) => {
                children(expression, &mut |child| self.child(child));
                if self.turns(expression) {
                    return;
                }
                let Some(walked) = self.joins(expression) else {
                    return self.chain(expression);
                };
                // A list that no loop makes is joined faster by the runtime, which measures it first.
                let mut chained = walked.clone();
                self.chain(&mut chained);
                if chained != walked {
                    *expression = chained;
                }
            }
            Child::Place(Place::Field(object, ..)) => self.child(Child::Expression(object)),
            Child::Place(Place::Element(outer, index)) => {
                self.child(Child::Place(outer));
                self.child(Child::Expression(index));
            }
            Child::Place(Place::Local(_)) => {}
            Child::Statement(statement) => self.statements(std::slice::from_mut(statement)),
            Child::Statements(statements) => self.statements(statements),
        }
    }

    /// Calls what the called function only hands its parameters to, as `fold` does, where the arguments can change places.
    fn direct(&self, expression: &mut Expression) {
        while let Expression::Call(called, arguments) = expression
            && let Function { parameters, asynchronous: false, yields: None, body, .. } = &self.functions[called.0]
            && let [Statement::Return(Some(Expression::Call(to, handed)))] = body.as_slice()
            && to != called
            && arguments.len() == *parameters
            && handed.len() == *parameters
            && arguments.iter().skip(1).all(is_still)
            && handed.first() == Some(&Expression::Local(LIST))
            && let Some(places) = places(handed)
        {
            *called = *to;
            *arguments = places.into_iter().map(|place| arguments[place].clone()).collect();
        }
    }

    /// The loop that makes each match of a pattern in a text, as the called function does.
    fn matches(&mut self, called: FunctionId) -> Option<usize> {
        if let Some(found) = self.matches.get(&called.0) {
            return Some(*found);
        }
        let taken = matches::matched(&self.functions[called.0])?;
        let places = taken.places(&self.functions[called.0])?;
        let places = self.add(places);
        self.effects.insert(places.0, Effect::Throws);
        let added = self.add(taken.walk(&self.functions[called.0], places)).0;
        self.matches.insert(called.0, added);

        Some(added)
    }

    /// Whether the function is a loop over matches, which throws before its first turn or never.
    fn is_of_matches(&self, function: usize) -> bool {
        self.matches.values().any(|walk| *walk == function)
    }

    /// The loop that cuts a text as the called function does.
    fn cuts(&mut self, called: FunctionId, arguments: &[Expression]) -> Option<usize> {
        if let Some(found) = self.matches(called) {
            return Some(found);
        }
        let end = pieces::cut(&self.functions[called.0], arguments)?;
        if let Some(found) = self.pieces.get(&(called.0, end.clone())) {
            return Some(*found);
        }
        let cuts = pieces::cuts(&end, &self.functions[called.0]);
        let added = self.add(cuts).0;
        self.pieces.insert((called.0, end), added);

        Some(added)
    }

    /// Has `text.characters().reversed()` read the text from its end, and `join` of that turn the text around, which is
    /// all there is to do then.
    fn turns(&mut self, expression: &mut Expression) -> bool {
        if let Expression::Runtime("sharp_list_reversed_references", _, taken) = expression
            && let [list] = taken.as_slice()
            && let Expression::Call(called, text) = pieces::bare(list)
            && pieces::cut(&self.functions[called.0], text) == Some(pieces::End::Character)
        {
            let text = text.clone();
            let backward = match self.backward {
                Some(backward) => backward,
                None => self.add(pieces::backward()),
            };
            self.backward = Some(backward);
            *expression = Expression::Call(backward, text);

            return true;
        }
        let Expression::Call(joins, arguments) = expression else {
            return false;
        };
        let [list, Expression::Text(separator)] = arguments.as_slice() else {
            return false;
        };
        let Expression::Call(called, text) = pieces::bare(list) else {
            return false;
        };
        if Some(*called) != self.backward || !separator.is_empty() || !is_join(&self.functions[joins.0]) {
            return false;
        }
        let text = Expression::Runtime("sharp_text_readable", Type::Text, text.clone());
        *expression = Expression::Runtime("sharp_text_turned", Type::Text, vec![text]);

        true
    }

    /// The call of `join` on the list another call makes, as a walk over that list.
    fn joins(&mut self, expression: &Expression) -> Option<Expression> {
        let Expression::Call(called, arguments) = expression else {
            return None;
        };
        let (mut list, [_, separator]) = (arguments.first()?, arguments.as_slice()) else {
            return None;
        };
        while let Expression::At(_, inner) = list {
            list = inner;
        }
        if !is_join(&self.functions[called.0]) || !matches!(list, Expression::Call(..)) {
            return None;
        }
        let separates = !matches!(separator, Expression::Text(text) if text.is_empty());
        let walk = match self.texts[usize::from(separates)] {
            Some(walk) => walk,
            None => self.add(text_walk(separates)),
        };
        self.texts[usize::from(separates)] = Some(walk);

        Some(Expression::Call(walk, arguments.clone()))
    }

    /// The call that counts the elements of each group, in place of the one that maps the groups to their counts.
    fn counted_groups(&mut self, expression: &Expression) -> Option<Expression> {
        let Expression::Call(maps, arguments) = expression else {
            return None;
        };
        let [list, lambda] = arguments.as_slice() else {
            return None;
        };
        let (groups, taken) = groups::grouped(list)?;
        let lambda = self.lambda(lambda)?;
        if !groups::maps(&self.functions[maps.0]) || !groups::is_count(&self.functions[lambda.0]) {
            return None;
        }
        let counts = groups::counted(&self.functions[groups.0])?;

        Some(Expression::Call(self.add(counts), taken.to_vec()))
    }

    /// Runs the call and the one that gives its list as one, where it is such a call.
    fn chain(&mut self, expression: &mut Expression) {
        self.direct(expression);
        if let Some(counts) = self.counted_groups(expression) {
            *expression = counts;
            return self.chain(expression);
        }
        let list = match expression {
            Expression::Count(list) => list,
            Expression::Call(_, arguments) => match arguments.first_mut() {
                Some(first) => first,
                None => return,
            },
            _ => return,
        };
        let Expression::Call(gives, taken) = bare(list) else {
            return;
        };
        let (gives, taken) = (*gives, taken.clone());
        let cuts = self.cuts(gives, &taken);
        let from = cuts.or_else(|| self.loops.get(&gives.0).copied()).unwrap_or(gives.0);
        if taken.is_empty() || !taken[1..].iter().all(is_still) {
            return;
        }
        let one = if self.is_of_matches(from) { Effect::None } else { self.effect_with(from, &taken) };
        let Expression::Call(reads, arguments) = expression else {
            if one < Effect::Other
                && let Some(counts) = counts(&self.functions[from])
            {
                *expression = Expression::Call(self.add(counts), taken);
            }
            return;
        };
        let (reads, others) = (*reads, arguments[1..].to_vec());
        let Some(fused) = joined(&self.functions[from], &self.functions[reads.0]) else {
            return;
        };
        let other = self.effect_with(reads.0, arguments);
        let leaves = leaves_early(&self.functions[reads.0].body);
        // Nothing a function writes changes the pieces of a text.
        let is_apart = cuts.is_some() || one.max(other) < Effect::Other;
        if !others.iter().all(is_still) || !is_apart || one == Effect::Throws && leaves {
            return;
        }
        let fused = self.add(fused);
        let called = if one == Effect::Throws && other == Effect::Throws {
            let again = self.again(fused, gives, reads, taken.len());
            self.loops.insert(again.0, fused.0);

            again
        } else {
            fused
        };
        *expression = Expression::Call(called, taken.into_iter().chain(others).collect());
    }

    /// Runs the turns of each `for` over a list that a call makes where that call adds each element.
    fn loops_over(
        &mut self,
        statements: &mut Vec<Statement>,
        locals: &mut Vec<Type>,
        uses: &[usize],
        changing: &HashSet<(usize, usize)>,
    ) {
        for statement in statements.iter_mut() {
            blocks(statement, &mut |statements| self.loops_over(statements, locals, uses, changing));
        }
        let mut at = 0;
        while at + 2 < statements.len() {
            if let Some(inlined) = self.loop_over(&statements[at..at + 3], locals, uses, changing) {
                at += inlined.len();
                let start = at - inlined.len();
                statements.splice(start..start + 3, inlined);
            } else {
                at += 1;
            }
        }
    }

    /// `[list = made(…); index = 0; loop]` as the loop of the function that makes the list, with the turns inside it.
    fn loop_over(
        &mut self,
        statements: &[Statement],
        locals: &mut Vec<Type>,
        uses: &[usize],
        changing: &HashSet<(usize, usize)>,
    ) -> Option<Vec<Statement>> {
        let [Statement::Set(list, value), Statement::Set(index, Expression::Int(0)), turns] = statements else {
            return None;
        };
        let Statement::Loop { condition, body, step, test_first: true } = turns else {
            return None;
        };
        let mut value = value;
        while let Expression::At(_, inner) = value {
            value = inner;
        }
        let Expression::Call(gives, arguments) = value else {
            return None;
        };
        let count = Expression::Count(Box::new(Expression::Local(*list)));
        let below = Expression::Binary(Binary::Less, Type::Int, Box::new(Expression::Local(*index)), Box::new(count));
        let (Statement::Set(held, Expression::Index(from, place, _)), turn) = body.split_first()? else {
            return None;
        };
        // The list is read by its count and by its element, and the index by those and by its step.
        let is_walk = *condition == below
            && **from == Expression::Local(*list)
            && **place == Expression::Local(*index)
            && step.as_slice() == [Statement::Evaluate(Expression::Assign(*index, Box::new(next(*index))))]
            && uses.get(list.0) == Some(&2)
            && uses.get(index.0) == Some(&3);
        let from = self.cuts(*gives, arguments).unwrap_or(gives.0);
        let gives = &self.functions[from];
        if !is_walk || gives.asynchronous || gives.yields.is_some() || arguments.len() != gives.parameters {
            return None;
        }
        let loops: Vec<usize> =
            (0..gives.body.len()).filter(|&at| matches!(gives.body[at], Statement::Loop { .. })).collect();
        let &[around] = loops.as_slice() else {
            return None;
        };
        let made = made(gives, around)?;
        let is_whole = gives.body.iter().all(is_plain)
            && matches!(&gives.body[around], Statement::Loop { body, .. } if adds_last(body, made));
        let gives = gives.clone();
        if !is_whole || !self.is_of_matches(from) && !self.is_apart(&gives, around, arguments, changing) {
            return None;
        }
        let first = locals.len();
        locals.extend(gives.locals.iter().copied());
        let own = |local: Local| Local(first + local.0);
        let mut written: Vec<Statement> =
            arguments.iter().enumerate().map(|(at, value)| Statement::Set(own(Local(at)), value.clone())).collect();
        let mut each = gives.body;
        each.truncate(around + 1);
        each.retain(|statement| !sets(statement, made));
        rename(&mut each, &own);
        if let Some(Statement::Loop { body, .. }) = each.last_mut() {
            instead_of_adding(body, own(made), &mut |value| {
                let mut written = vec![Statement::Set(*held, value)];
                written.extend(turn.iter().cloned());

                written
            });
        }
        written.append(&mut each);

        Some(written)
    }

    /// Whether other code can run between the turns of the loop that stands `around` in the function. What it throws
    /// before the first turn comes before that code either way.
    fn is_apart(
        &mut self,
        gives: &Function,
        around: usize,
        arguments: &[Expression],
        changing: &HashSet<(usize, usize)>,
    ) -> bool {
        let part = |body: &[Statement]| Function { body: body.to_vec(), ..gives.clone() };
        let (before, turns) = (part(&gives.body[..around]), part(&gives.body[around..]));
        let mut turns = turns;
        leave_strides_out(&mut turns.body, &gives.body[..around], arguments);

        self.effect_with_reads(&before, arguments, changing) < Effect::Other
            && self.effect_with_reads(&turns, arguments, changing) == Effect::None
    }

    /// What the function does where it is called with the arguments. One that reads what the program changes can't have
    /// other code run between its turns.
    fn effect_with_reads(
        &mut self,
        function: &Function,
        arguments: &[Expression],
        changing: &HashSet<(usize, usize)>,
    ) -> Effect {
        let lambdas: Vec<Option<FunctionId>> = arguments.iter().map(|argument| self.lambda(argument)).collect();
        let mut body = function.body.clone();
        leave_safe_out(&mut body);
        let effect = self.effect_of(&body, &lambdas, true);
        let mut reads = false;
        let mut pending: Vec<&[Statement]> = vec![&function.body];
        let mut seen: Vec<usize> = Vec::new();
        let mut called: Vec<usize> = lambdas.iter().flatten().map(|function| function.0).collect();
        while let Some(body) = pending.pop() {
            each_in(body, &mut |node| match node {
                Node::Expression(Expression::Field(_, class, index)) => reads |= changing.contains(&(class.0, *index)),
                Node::Expression(Expression::Call(function, _) | Expression::New(_, function, _)) => {
                    called.push(function.0);
                }
                _ => {}
            });
            for function in std::mem::take(&mut called) {
                if !seen.contains(&function) {
                    seen.push(function);
                    pending.push(&self.functions[function].body);
                }
            }
        }

        if reads { Effect::Other } else { effect }
    }

    fn add(&mut self, function: Function) -> FunctionId {
        self.functions.push(function);

        FunctionId(self.functions.len() - 1)
    }

    /// The function that runs the chain as one loop, and as it is written where that throws. The function that gives
    /// the list takes the `first` of its parameters.
    fn again(&mut self, fused: FunctionId, gives: FunctionId, reads: FunctionId, first: usize) -> FunctionId {
        let Function { name, parameters, locals, returns, .. } = &self.functions[fused.0];
        let read = |locals: std::ops::Range<usize>| locals.map(|local| Expression::Local(Local(local))).collect();
        let all: Vec<Expression> = read(0..*parameters);
        let mut second = vec![Expression::Call(gives, read(0..first))];
        second.extend(all[first..].iter().cloned());
        let once = Statement::Try {
            body: vec![Statement::Return(Some(Expression::Call(fused, all)))],
            catches: vec![Catch { types: Vec::new(), local: None, body: Vec::new() }],
            finally: Vec::new(),
        };
        let function = Function {
            name: [name.as_slice(), b"$again"].concat(),
            parameters: *parameters,
            locals: locals[..*parameters].to_vec(),
            returns: *returns,
            asynchronous: false,
            yields: None,
            body: vec![once, Statement::Return(Some(Expression::Call(reads, second)))],
        };

        self.add(function)
    }

    /// What the function does where it is called with the arguments, whose function values it calls.
    fn effect_with(&mut self, function: usize, arguments: &[Expression]) -> Effect {
        let lambdas: Vec<Option<FunctionId>> = arguments.iter().map(|argument| self.lambda(argument)).collect();
        let body = self.functions[function].body.clone();

        self.effect_of(&body, &lambdas, true)
    }

    /// The function a value that is made here runs, where it is a function value.
    fn lambda(&self, value: &Expression) -> Option<FunctionId> {
        let class = match value {
            Expression::At(_, value) | Expression::Initialize(value, ..) => return self.lambda(value),
            Expression::Allocate(class) => class,
            _ => return None,
        };

        self.classes[class.0].methods.first().copied().flatten()
    }

    fn effect(&mut self, function: FunctionId, constructs: bool) -> Effect {
        if let Some(found) = self.effects.get(&function.0) {
            return *found;
        }
        // One that calls itself may never end.
        self.effects.insert(function.0, Effect::Other);
        let Function { asynchronous, yields, body, .. } = &self.functions[function.0];
        if *asynchronous || yields.is_some() || body.is_empty() {
            return Effect::Other;
        }
        let body = body.clone();
        let effect = self.effect_of(&body, &[], constructs);
        self.effects.insert(function.0, effect);

        effect
    }

    /// What a function of the chain does where it calls one that goes over a list with the arguments, which ends.
    fn effect_of_walk(&mut self, function: FunctionId, arguments: &[Expression]) -> Option<Effect> {
        if self.within >= DEEP || walks(&self.functions[function.0]).is_none() {
            return None;
        }
        self.within += 1;
        let effect = self.effect_with(function.0, arguments);
        self.within -= 1;

        Some(effect)
    }

    /// `reads` says that the first local is the list of a walk, whose loop stays inside it, or the object a constructor
    /// writes.
    fn effect_of(&mut self, body: &[Statement], lambdas: &[Option<FunctionId>], own: bool) -> Effect {
        let mut found = Effect::None;
        let mut called: Vec<(FunctionId, bool, &[Expression])> = Vec::new();
        each_in(body, &mut |node| {
            let effect = match node {
                Node::Entered | Node::Left => Effect::None,
                Node::Statement(statement) => match statement {
                    Statement::Line(_)
                    | Statement::Instance
                    | Statement::Shown(_)
                    | Statement::Inline(_)
                    | Statement::Set(..)
                    | Statement::Evaluate(_)
                    | Statement::If { .. }
                    | Statement::Return(_)
                    | Statement::Append(Place::Local(_), _)
                    | Statement::Break(_)
                    | Statement::Continue(_) => Effect::None,
                    Statement::Throw(_) => Effect::Throws,
                    // Any other loop may never end, or runs long before the chain is run again.
                    Statement::Loop { .. } if !lambdas.is_empty() => Effect::None,
                    _ => Effect::Other,
                },
                Node::Expression(expression) => match expression {
                    Expression::Int(_)
                    | Expression::Float(_)
                    | Expression::Bool(_)
                    | Expression::Text(_)
                    | Expression::Join(_)
                    | Expression::IntToText(_)
                    | Expression::Local(_)
                    | Expression::Assign(..)
                    | Expression::Then(..)
                    | Expression::Allocate(_)
                    | Expression::Initialize(..)
                    | Expression::And(..)
                    | Expression::Or(..)
                    | Expression::Conditional(..)
                    | Expression::List(..)
                    | Expression::ListJoin(..)
                    | Expression::Find(..)
                    | Expression::Null(_)
                    | Expression::Some(_)
                    | Expression::IsNull(_)
                    | Expression::Unwrap(_)
                    | Expression::Count(_)
                    | Expression::TextLength(_)
                    | Expression::Size(_)
                    | Expression::Lookup(_, _, Type::Int | Type::Text, _)
                    | Expression::Has(_, _, Type::Int | Type::Text)
                    | Expression::Table { key: Type::Int | Type::Text, .. }
                    | Expression::At(..)
                    | Expression::IntToFloat(_)
                    | Expression::Exception(..) => Effect::None,
                    Expression::Put(place, _, _, Type::Int | Type::Text) if matches!(**place, Place::Local(_)) => {
                        Effect::None
                    }
                    Expression::Field(_, class, _) if self.classes[class.0].late.is_empty() => Effect::None,
                    Expression::Runtime(symbol, ..) | Expression::Given(symbol, ..)
                        if only_reads(symbol) || symbol.starts_with("sharp_hash_") && *symbol != "sharp_hash_any" =>
                    {
                        Effect::None
                    }
                    Expression::Index(list, ..) if own && **list == Expression::Local(LIST) => Effect::None,
                    Expression::SetField(object, ..) if own && **object == Expression::Local(LIST) => Effect::None,
                    Expression::Unary(Unary::Not | Unary::BitwiseNot | Unary::NegateFloat, _) => Effect::None,
                    Expression::Binary(operator, kind, ..) => match operator {
                        Binary::Equal
                        | Binary::NotEqual
                        | Binary::Less
                        | Binary::LessOrEqual
                        | Binary::Greater
                        | Binary::GreaterOrEqual
                        | Binary::Compare
                        | Binary::BitwiseAnd
                        | Binary::BitwiseOr
                        | Binary::BitwiseXor => Effect::None,
                        Binary::Add | Binary::Subtract | Binary::Multiply if *kind == Type::Float => Effect::None,
                        _ => Effect::Throws,
                    },
                    Expression::Index(..)
                    | Expression::Throw(..)
                    | Expression::Unary(..)
                    | Expression::FloatToInt(_) => Effect::Throws,
                    Expression::Call(function, arguments) => {
                        called.push((*function, false, arguments));
                        Effect::None
                    }
                    Expression::New(_, constructor, _) => {
                        called.push((*constructor, true, &[]));
                        Effect::None
                    }
                    Expression::Invoke(0, _, values) => match values.first() {
                        Some(Expression::Local(Local(taken))) if let Some(Some(function)) = lambdas.get(*taken) => {
                            called.push((*function, false, &[]));
                            Effect::None
                        }
                        _ => Effect::Other,
                    },
                    _ => Effect::Other,
                },
            };
            found = found.max(effect);
        });
        for (function, constructs, arguments) in called {
            if found < Effect::Other {
                let walked = self.effect_of_walk(function, arguments);
                found = found.max(walked.unwrap_or_else(|| self.effect(function, constructs)));
            }
        }

        found
    }
}

/// Whether the runtime's function works its result out from what it is given alone, and throws nothing.
fn only_reads(symbol: &str) -> bool {
    const READS: [&str; 17] = [
        "sharp_abs_float",
        "sharp_ceil",
        "sharp_floor",
        "sharp_greater_int",
        "sharp_intval",
        "sharp_is_numeric",
        "sharp_lesser_int",
        "sharp_preg_number",
        "sharp_preg_place_after",
        "sharp_preg_set_of",
        "sharp_round",
        "sharp_sqrt",
        "sharp_strlen",
        "sharp_strtolower",
        "sharp_strtoupper",
        "sharp_trim_characters",
        "sharp_trim_text",
    ];

    ["sharp_text_", "sharp_mb_", "sharp_str_", "sharp_list_slice_", "sharp_list_sorted_"]
        .iter()
        .any(|start| symbol.starts_with(start))
        || READS.contains(&symbol)
}

/// The fields that code changes once their object is made.
fn fields_written(functions: &[Function]) -> HashSet<(usize, usize)> {
    let mut constructors = HashSet::default();
    for function in functions {
        each_in(&function.body, &mut |node| {
            if let Node::Expression(Expression::New(_, constructor, _)) = node {
                constructors.insert(constructor.0);
            }
        });
    }
    let mut written = HashSet::default();
    for (index, function) in functions.iter().enumerate() {
        let mut write = |object: &Expression, class: usize, field: usize| {
            if !constructors.contains(&index) || *object != Expression::Local(LIST) {
                written.insert((class, field));
            }
        };
        each_in(&function.body, &mut |node| {
            let mut place = match node {
                Node::Expression(Expression::SetField(object, class, field, _)) => {
                    write(object, class.0, *field);
                    return;
                }
                Node::Expression(
                    Expression::Mutate(_, place, ..)
                    | Expression::Put(place, ..)
                    | Expression::Remove(place, ..)
                    | Expression::SetElement(place, ..),
                ) => place.as_ref(),
                Node::Statement(
                    Statement::Clear(place, _)
                    | Statement::Append(place, _)
                    | Statement::ArraySet(place, ..)
                    | Statement::ArrayPush(place, _)
                    | Statement::ArrayIncrement(place, _),
                ) => place,
                _ => return,
            };
            while let Place::Element(outer, _) = place {
                place = outer;
            }
            if let Place::Field(object, class, field) = place {
                write(object, class.0, *field);
            }
        });
    }

    written
}

/// Leaves out what can't throw in the one loop of the body that counts up to how many elements lists have: the reads of
/// those at the index, and the step to the next one.
fn leave_safe_out(body: &mut [Statement]) {
    for statement in body {
        let Statement::Loop { condition, body, step, test_first: true } = statement else {
            continue;
        };
        let mut below = Vec::new();
        bounds(condition, &mut below);
        let [(index, _), ..] = below.as_slice() else {
            continue;
        };
        let index = *index;
        let mut changed = false;
        each_in(body, &mut |node| {
            changed |= match node {
                Node::Statement(Statement::Set(set, _))
                | Node::Expression(
                    Expression::Assign(set, _) | Expression::Replace(set, _) | Expression::Address(set),
                ) => *set == index || below.iter().any(|(_, list)| list == set),
                Node::Statement(Statement::Append(Place::Local(set), _)) => below.iter().any(|(_, list)| list == set),
                Node::Statement(Statement::Loop { .. }) => true,
                _ => false,
            };
        });
        if changed || below.iter().any(|(other, _)| *other != index) {
            continue;
        }
        for statement in body.iter_mut() {
            parts(statement, &mut |child| leave_reads_out(child, index, &below));
        }
        let steps = |statement: &Statement| match statement {
            Statement::Set(set, value) => *set == index && *value == next(index),
            Statement::Evaluate(value) => {
                let mut value = value;
                while let Expression::At(_, inner) = value {
                    value = inner;
                }
                *value == Expression::Assign(index, Box::new(next(index)))
            }
            _ => false,
        };
        step.retain(|statement| !steps(statement));
    }
}

/// Leaves out what can't throw in the first of the statements, a loop whose index goes from 0 to how many elements a
/// list has by a step that an argument gives: the sum of the index and the step, and what is left after the index.
/// `before` are the statements before it.
fn leave_strides_out(turns: &mut [Statement], before: &[Statement], arguments: &[Expression]) {
    const LONGEST: i64 = 1 << 40;
    let Some(Statement::Loop { condition, body, step, test_first: true }) = turns.first_mut() else {
        return;
    };
    let Expression::Binary(Binary::Less, Type::Int, index, count) = bare(condition).clone() else {
        return;
    };
    let (&Expression::Local(index), &Expression::Local(count)) = (&*index, &*count) else {
        return;
    };
    let is_count =
        |statement: &Statement| matches!(statement, Statement::Set(set, Expression::Count(_)) if *set == count);
    let starts = before.contains(&Statement::Set(index, Expression::Int(0))) && before.iter().any(is_count);
    let [Statement::Evaluate(steps)] = step.as_mut_slice() else {
        return;
    };
    let Expression::Assign(set, longer) = bare(steps) else {
        return;
    };
    let Expression::Binary(Binary::Add, Type::Int, from, by) = bare(longer).clone() else {
        return;
    };
    let is_short = matches!(*by, Expression::Local(by)
        if matches!(arguments.get(by.0), Some(Expression::Int(by)) if (1..=LONGEST).contains(by)));
    if !starts || *set != index || *from != Expression::Local(index) || !is_short {
        return;
    }
    let safe = [
        Expression::Binary(Binary::Add, Type::Int, from, by.clone()),
        Expression::Binary(
            Binary::Subtract,
            Type::Int,
            Box::new(Expression::Local(count)),
            Box::new(Expression::Local(index)),
        ),
    ];
    let mut changed = false;
    each_in(body, &mut |node| {
        changed_by(node, &mut |local| changed |= [index, count].contains(&local) || *by == Expression::Local(local));
    });
    if changed {
        return;
    }
    step.clear();
    for statement in body {
        parts(statement, &mut |child| leave_out(child, &safe));
    }
}

/// Puts 0 in the place of each of the expressions.
fn leave_out(child: Child<'_>, safe: &[Expression]) {
    match child {
        Child::Expression(expression) => {
            if safe.contains(expression) {
                *expression = Expression::Int(0);
            } else {
                children(expression, &mut |child| leave_out(child, safe));
            }
        }
        Child::Place(_) => {}
        Child::Statement(statement) => parts(statement, &mut |child| leave_out(child, safe)),
        Child::Statements(statements) => {
            for statement in statements {
                parts(statement, &mut |child| leave_out(child, safe));
            }
        }
    }
}

/// The index and the list of each `index < list.count()` that holds where the condition does.
fn bounds(condition: &Expression, found: &mut Vec<(Local, Local)>) {
    match condition {
        Expression::At(_, condition) => bounds(condition, found),
        Expression::And(one, other) => {
            bounds(one, found);
            bounds(other, found);
        }
        Expression::Binary(Binary::Less, Type::Int, index, count) => {
            if let (Expression::Local(index), Expression::Count(list)) = (&**index, &**count)
                && let Expression::Local(list) = **list
            {
                found.push((*index, list));
            }
        }
        _ => {}
    }
}

fn leave_reads_out(child: Child<'_>, index: Local, below: &[(Local, Local)]) {
    match child {
        Child::Expression(expression) => {
            if let Expression::Index(list, at, _) = expression
                && let Expression::Local(list) = **list
                && **at == Expression::Local(index)
                && below.contains(&(index, list))
            {
                *expression = Expression::Local(list);
                return;
            }
            children(expression, &mut |child| leave_reads_out(child, index, below));
        }
        Child::Statement(statement) => parts(statement, &mut |child| leave_reads_out(child, index, below)),
        Child::Statements(statements) => {
            for statement in statements {
                parts(statement, &mut |child| leave_reads_out(child, index, below));
            }
        }
        Child::Place(_) => {}
    }
}

/// Whether what a turn adds to the list is the last thing it does, so what goes on with the next turn ends it.
fn adds_last(body: &[Statement], made: Local) -> bool {
    let adds = |statements: &[Statement]| {
        let mut adds = false;
        each_in(statements, &mut |node| {
            adds |= matches!(node, Node::Statement(Statement::Append(Place::Local(local), _)) if *local == made);
        });

        adds
    };
    let Some((last, others)) = body.split_last() else {
        return false;
    };

    !adds(others)
        && match last {
            Statement::Append(..) => true,
            Statement::If { then, otherwise, .. } => {
                (!adds(then) || adds_last(then, made)) && (!adds(otherwise) || adds_last(otherwise, made))
            }
            _ => false,
        }
}

/// The call or the list below what only says where it is written.
fn bare(mut expression: &mut Expression) -> &mut Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}

/// Which parameter each argument is, where each parameter is one of them.
fn places(arguments: &[Expression]) -> Option<Vec<usize>> {
    let places: Vec<usize> = arguments
        .iter()
        .map(|argument| match argument {
            Expression::Local(local) => Some(local.0),
            _ => None,
        })
        .collect::<Option<_>>()?;

    (0..places.len()).all(|place| places.contains(&place)).then_some(places)
}

/// Whether working the expression out changes nothing and reads nothing that a function of the chain could change.
fn is_still(expression: &Expression) -> bool {
    match expression {
        Expression::Int(_)
        | Expression::Float(_)
        | Expression::Bool(_)
        | Expression::Text(_)
        | Expression::Null(_)
        | Expression::Allocate(_)
        | Expression::Local(_) => true,
        Expression::At(_, value) | Expression::Field(value, ..) => is_still(value),
        Expression::Initialize(object, _, values) => {
            is_still(object) && values.iter().all(|(_, value)| is_still(value))
        }
        _ => false,
    }
}

fn next(index: Local) -> Expression {
    Expression::Binary(Binary::Add, Type::Int, Box::new(Expression::Local(index)), Box::new(Expression::Int(1)))
}

/// Whether the function joins the texts of a list with another text between each two.
pub(crate) fn is_join(function: &Function) -> bool {
    let [Statement::Return(Some(Expression::Runtime("sharp_implode", _, joined)))] = function.body.as_slice() else {
        return false;
    };

    joined.as_slice() == [Expression::Local(Local(1)), Expression::Local(LIST)]
}

/// The function that joins the texts of its list, with its second parameter between them where it `separates` them.
fn text_walk(separates: bool) -> Function {
    let [separator, text, index, held] = [1, 2, 3, 4].map(Local);
    let longer = |parts: &[Local]| {
        let parts = parts.iter().map(|part| Expression::Local(*part)).collect();

        vec![Statement::Set(text, Expression::Join(parts))]
    };
    let mut body = vec![Statement::Set(
        held,
        Expression::Index(Box::new(Expression::Local(LIST)), Box::new(Expression::Local(index)), Type::Text),
    )];
    if separates {
        let zero = Box::new(Expression::Int(0));
        body.push(Statement::If {
            condition: Expression::Binary(Binary::Greater, Type::Int, Box::new(Expression::Local(index)), zero),
            then: longer(&[text, separator, held]),
            otherwise: longer(&[text, held]),
        });
    } else {
        body.extend(longer(&[text, held]));
    }
    let count = Expression::Count(Box::new(Expression::Local(LIST)));
    let turns = Statement::Loop {
        condition: Expression::Binary(Binary::Less, Type::Int, Box::new(Expression::Local(index)), Box::new(count)),
        body,
        step: vec![Statement::Set(index, next(index))],
        test_first: true,
    };

    Function {
        name: b"join".to_vec(),
        parameters: 2,
        locals: vec![Type::List(Element::Counted), Type::Text, Type::Text, Type::Int, Type::Text],
        returns: Some(Type::Text),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::Set(text, Expression::Text(Vec::new())),
            Statement::Set(index, Expression::Int(0)),
            turns,
            Statement::Return(Some(Expression::Local(text))),
        ],
    }
}

/// Where the one loop of a function stands in it.
fn one_loop(function: &Function) -> Option<usize> {
    if function.asynchronous || function.yields.is_some() {
        return None;
    }
    let mut loops = (0..function.body.len()).filter(|&at| matches!(function.body[at], Statement::Loop { .. }));
    let at = loops.next()?;

    (loops.next().is_none() && function.body.iter().all(is_plain)).then_some(at)
}

/// Where the loop of a function that goes over its first parameter once stands in it, with the local that counts the
/// turns and the one that holds the element.
fn walks(function: &Function) -> Option<(usize, Local, Local)> {
    if function.asynchronous || function.yields.is_some() || !matches!(function.locals.first(), Some(Type::List(_))) {
        return None;
    }
    let mut loops = function.body.iter().enumerate().filter(|(_, held)| matches!(held, Statement::Loop { .. }));
    let (at, Statement::Loop { condition, body, step, test_first: true }) = loops.next()? else {
        return None;
    };
    let Expression::Binary(Binary::Less, Type::Int, index, count) = condition else {
        return None;
    };
    let &Expression::Local(index) = &**index else {
        return None;
    };
    let Some(Statement::Set(held, Expression::Index(list, place, _))) = body.first() else {
        return None;
    };
    let whole = **count == Expression::Count(Box::new(Expression::Local(LIST)))
        && **list == Expression::Local(LIST)
        && **place == Expression::Local(index)
        && *step == [Statement::Set(index, next(index))]
        && function.body[..at].contains(&Statement::Set(index, Expression::Int(0)));

    (whole && loops.next().is_none() && function.body.iter().all(is_plain)).then_some((at, index, *held))
}

/// Whether the statement can stand in another function, inside or outside its loop.
fn is_plain(statement: &Statement) -> bool {
    match statement {
        Statement::Set(..)
        | Statement::Evaluate(_)
        | Statement::Return(Some(_))
        | Statement::Throw(_)
        | Statement::Append(Place::Local(_), _) => true,
        Statement::If { then, otherwise, .. } => then.iter().chain(otherwise).all(is_plain),
        Statement::Loop { body, .. } => body.iter().all(is_plain),
        _ => false,
    }
}

/// Whether the loop of a walk can end before the last element.
fn leaves_early(body: &[Statement]) -> bool {
    body.iter().any(|statement| match statement {
        Statement::Loop { body, .. } => {
            let mut leaves = false;
            each_in(body, &mut |node| leaves |= matches!(node, Node::Statement(Statement::Return(_))));

            leaves
        }
        _ => false,
    })
}

/// The local that holds the list a walk makes, which it only adds to, in one place, and then gives.
fn made(function: &Function, at: usize) -> Option<Local> {
    let [Statement::Return(Some(Expression::Local(made)))] = &function.body[at + 1..] else {
        return None;
    };
    let made = *made;
    let (mut starts, mut adds, mut others) = (0, 0, 0);
    each_in(&function.body, &mut |node| match node {
        Node::Expression(Expression::Local(local)) => others += usize::from(*local == made),
        Node::Statement(Statement::Append(Place::Local(local), _)) => adds += usize::from(*local == made),
        Node::Statement(Statement::Set(local, value)) if *local == made => match value {
            Expression::List(_, values) if values.is_empty() => starts += 1,
            _ => others += 1,
        },
        _ => {}
    });
    let starts_first = function.body[..at].iter().any(|statement| sets(statement, made));

    ((starts, adds, others) == (1, 1, 1) && starts_first && !leaves_early(&function.body)).then_some(made)
}

fn sets(statement: &Statement, local: Local) -> bool {
    matches!(statement, Statement::Set(set, _) if *set == local)
}

/// The function that counts what the one that makes a list adds to it.
fn counts(gives: &Function) -> Option<Function> {
    let at = one_loop(gives)?;
    let made = made(gives, at)?;
    let mut counts = gives.clone();
    counts.name.extend(b".count");
    counts.returns = Some(Type::Int);
    counts.locals[made.0] = Type::Int;
    for statement in &mut counts.body {
        if sets(statement, made) {
            *statement = Statement::Set(made, Expression::Int(0));
        }
    }
    let Statement::Loop { body, .. } = &mut counts.body[at] else {
        return None;
    };
    instead_of_adding(body, made, &mut |value| vec![Statement::Evaluate(value), Statement::Set(made, next(made))]);

    Some(counts)
}

/// Puts what `turn` makes of the value in the place of the statement that adds it to the list.
fn instead_of_adding(body: &mut Vec<Statement>, made: Local, turn: &mut dyn FnMut(Expression) -> Vec<Statement>) {
    let mut written = Vec::with_capacity(body.len());
    for mut statement in std::mem::take(body) {
        match statement {
            Statement::Append(Place::Local(local), value) if local == made => {
                written.extend(turn(value));
                continue;
            }
            Statement::If { ref mut then, ref mut otherwise, .. } => {
                instead_of_adding(then, made, turn);
                instead_of_adding(otherwise, made, turn);
            }
            Statement::Loop { ref mut body, .. } => instead_of_adding(body, made, turn),
            _ => {}
        }
        written.push(statement);
    }
    *body = written;
}

/// The function that runs both in one loop, or none where the first does not make a list the second goes over. It takes
/// what the first does, then what the second takes after its list.
fn joined(gives: &Function, reads: &Function) -> Option<Function> {
    let at = one_loop(gives)?;
    let made = made(gives, at)?;
    let (turns, index, held) = walks(reads)?;
    let others = reads.parameters - 1;
    let first = |local: Local| if local.0 < gives.parameters { local } else { Local(local.0 + others) };
    let second = |local: Local| match local.0.checked_sub(reads.parameters) {
        Some(own) => Local(gives.locals.len() + others + own),
        None => Local(gives.parameters + local.0 - 1),
    };
    let (mut one, mut other) = (gives.body.clone(), reads.body.clone());
    let after = other.split_off(turns + 1);
    let Some(Statement::Loop { body: mut turn, .. }) = other.pop() else {
        return None;
    };
    turn.remove(0);
    // What comes after the loop knows how many elements there were by its turns.
    let mut after = after;
    let count = Expression::Count(Box::new(Expression::Local(LIST)));
    for statement in &mut after {
        parts(statement, &mut |child| put_for(child, &count, &Expression::Local(index)));
    }
    let mut names_list = false;
    for statements in [&other, &turn, &after] {
        each_in(statements, &mut |node| {
            names_list |= matches!(node, Node::Expression(Expression::Local(LIST)));
        });
    }
    if names_list {
        return None;
    }
    one.truncate(at + 1);
    let Some(Statement::Loop { body: mut each, condition, step, test_first }) = one.pop() else {
        return None;
    };
    one.retain(|statement| !sets(statement, made));
    rename(&mut one, &first);
    let mut around = [Statement::Loop { condition, body: Vec::new(), step, test_first }];
    rename(&mut around, &first);
    rename(&mut each, &first);
    for statements in [&mut other, &mut turn, &mut after] {
        rename(statements, &second);
    }
    let (index, held) = (second(index), second(held));
    let only_joined = is_only_joined(&turn, held) && !reads_local(&after, held);
    instead_of_adding(&mut each, first(made), &mut |value| {
        let is_part = matches!(&value, Expression::Runtime("sharp_text_part", ..));
        let mut written = Vec::with_capacity(turn.len() + 2);
        // The bytes of a part of a text are copied from where they are into the text they are joined to.
        if only_joined && is_part {
            let mut turn = turn.clone();
            for statement in &mut turn {
                parts(statement, &mut |child| put_for(child, &Expression::Local(held), &value));
            }
            written.append(&mut turn);
        } else {
            written.push(Statement::Set(held, value));
            written.extend(turn.iter().cloned());
        }
        written.push(Statement::Set(index, next(index)));

        written
    });
    let [mut around] = around;
    if let Statement::Loop { body, .. } = &mut around {
        *body = each;
    }
    let (own, inner) = gives.locals.split_at(gives.parameters);
    let (taken, rest) = reads.locals.split_at(reads.parameters);

    Some(Function {
        name: [gives.name.as_slice(), b".", &reads.name].concat(),
        parameters: gives.parameters + others,
        locals: [own, &taken[1..], inner, rest].concat(),
        returns: reads.returns,
        asynchronous: false,
        yields: None,
        body: one.into_iter().chain(other).chain([around]).chain(after).collect(),
    })
}

/// Whether each read of the local is one that joins its text to others.
fn is_only_joined(statements: &[Statement], local: Local) -> bool {
    let (mut reads, mut joins) = (0, 0);
    each_in(statements, &mut |node| match node {
        Node::Expression(Expression::Local(read)) => reads += usize::from(*read == local),
        Node::Expression(Expression::Join(joined)) => {
            joins += joined.iter().filter(|part| **part == Expression::Local(local)).count();
        }
        _ => {}
    });

    reads == joins
}

fn reads_local(statements: &[Statement], local: Local) -> bool {
    let mut reads = false;
    each_in(statements, &mut |node| {
        reads |= matches!(node, Node::Expression(Expression::Local(read)) if *read == local);
    });

    reads
}

/// Puts the one expression in the place of the other, wherever it stands.
fn put_for(child: Child<'_>, of: &Expression, by: &Expression) {
    match child {
        Child::Expression(expression) if expression == of => *expression = by.clone(),
        Child::Expression(expression) => children(expression, &mut |child| put_for(child, of, by)),
        Child::Statements(statements) => {
            for statement in statements {
                parts(statement, &mut |child| put_for(child, of, by));
            }
        }
        Child::Statement(statement) => parts(statement, &mut |child| put_for(child, of, by)),
        Child::Place(_) => {}
    }
}

/// Gives each local its new name. The statements are those of [`is_plain`].
fn rename(statements: &mut [Statement], name: &dyn Fn(Local) -> Local) {
    for statement in statements {
        if let Statement::Set(local, _) | Statement::Append(Place::Local(local), _) = statement {
            *local = name(*local);
        }
        parts(statement, &mut |child| match child {
            Child::Statements(statements) => rename(statements, name),
            // The place of an `Append` is named above.
            Child::Place(_) => {}
            child => rename_in(child, name),
        });
    }
}

fn rename_in(child: Child<'_>, name: &dyn Fn(Local) -> Local) {
    match child {
        Child::Expression(expression) => {
            if let Expression::Local(local) | Expression::Assign(local, _) | Expression::Replace(local, _) = expression
            {
                *local = name(*local);
            }
            children(expression, &mut |child| rename_in(child, name));
        }
        Child::Place(Place::Local(local)) => *local = name(*local),
        Child::Place(Place::Field(object, ..)) => rename_in(Child::Expression(object), name),
        Child::Place(Place::Element(outer, index)) => {
            rename_in(Child::Place(outer), name);
            rename_in(Child::Expression(index), name);
        }
        Child::Statement(statement) => rename(std::slice::from_mut(statement), name),
        Child::Statements(statements) => rename(statements, name),
    }
}
