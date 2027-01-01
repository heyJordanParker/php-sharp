//! Works the values of a list out in the one loop that reads it, so the list is never made, as Rust's iterators do.
//!
//! `names.filter(name => name.isNotEmpty()).map(name => name.length())` makes a list that the next function reads once
//! and frees. Where working out each value of it changes nothing and can't throw, no code tells whether that happens
//! before the loop or in it, so the loop runs over what the list is made from. Where it can throw, and the code that
//! reads the list does nothing but work a value out as well, the two loops are one until something throws. The function
//! then starts again with a loop for each, so that what the program sees is thrown as the source says.

use mago_hash::HashMap;

use super::borrow;
use super::borrow::Node;
use super::borrow::Written;
use super::borrow::each;
use super::borrow::each_in;
use super::borrow::each_named;
use super::borrow::each_statement;
use super::borrow::each_written;
use super::borrow::without_site;
use super::copied::cut_again;
use super::flattened::Unset;
use super::flattened::is_safe_where;
use super::flattened::is_set;
use super::flattened::unset;
use super::joined::is_join;
use super::lanes::literal;
use super::spans::PARTS;
use crate::mir::Binary;
use crate::mir::Catch;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

const ROOM: &str = "sharp_list_room_";
const MOST: &str = "sharp_list_most_";
const FIT: &str = "sharp_list_fit_";

pub(super) fn with_fused(mut program: Program) -> Program {
    if program.classes.iter().any(|class| class.destructs) {
        return program;
    }
    let written = borrow::written(&program, &borrow::constructors(&program));
    let unset = unset(&program);
    let mut fused = Fused {
        joins: program.functions.iter().map(is_join).collect(),
        loops: None,
        reversed: HashMap::default(),
        counts: HashMap::default(),
        safe: Vec::new(),
        quiet: borrow::quiet(&program),
        makers: Vec::new(),
        written,
        unset,
        joined: HashMap::default(),
        splits: HashMap::default(),
    };
    fused.find_safe(&program.functions);
    fused.makers = program.functions.iter().map(|function| fused.maker(function)).collect();
    for at in 0..program.functions.len() {
        if let Some(cuts) = cutting(&program.functions[at], &program.functions) {
            let found = fused.maker(&cuts);
            fused.makers[at] = found.map(|found| Maker { of: Some(program.functions.len()), ..found });
            fused.makers.push(None);
            fused.safe.push(None);
            program.functions.push(cuts);
        } else if let Some(cuts) = splitting(&program.functions[at]) {
            fused.splits.insert(at, program.functions.len());
            fused.makers.push(fused.maker(&cuts));
            fused.safe.push(None);
            program.functions.push(cuts);
        }
    }
    if fused.makers.iter().all(Option::is_none) {
        program.functions.truncate(fused.written.len() - 1);

        return program;
    }
    for at in 0..fused.written.len() - 1 {
        let mut body = std::mem::take(&mut program.functions[at].body);
        walk::statements(&mut body, &mut Calls { fused: &mut fused, functions: &mut program.functions });
        let mut function = program.functions[at].clone();
        function.body = body;
        if function.yields.is_none() {
            fused.reverses(&mut function, &mut program.functions);
            while fused.joins(&mut function, &program.functions, false) {}
        }
        fused.makers[at] = fused.maker(&function);
        program.functions[at] = function;
    }

    program
}

/// A function that makes a list in one loop over its parameters, and does nothing else that code can tell.
struct Maker {
    list: Local,
    /// The parameters whose elements the loop reads, up to the end of the shortest.
    reads: Vec<Local>,
    /// Whether a turn may add nothing.
    leaves_out: bool,
    /// Whether it reads a field that some code writes, so that when it does matters.
    sees_changes: bool,
    /// Whether a turn can throw.
    throws: bool,
    /// The function whose loop it is, where that is another one.
    of: Option<usize>,
}

struct Fused {
    /// The functions that join the texts of a list, and those that do so in a loop: with their second argument between
    /// the texts, and with nothing.
    joins: Vec<bool>,
    loops: Option<[usize; 2]>,
    /// The function that gives the values of a list of each type, last first.
    reversed: HashMap<(Type, Type), usize>,
    /// The function that counts the values of a list of each type one by one.
    counts: HashMap<Type, usize>,
    /// Which functions change nothing and can't throw, and whether each reads a field that some code writes.
    safe: Vec<Option<bool>>,
    /// Which functions only work a number out, and may throw.
    quiet: Vec<bool>,
    makers: Vec<Option<Maker>>,
    /// The fields that each function writes, and then those that any code does.
    written: Vec<Written>,
    unset: Unset,
    /// The functions that read their parameter's values as they are worked out, by the one they are written from, the
    /// place of the parameter and what makes the list. None where that can't be.
    joined: HashMap<(usize, usize, usize), Option<FunctionId>>,
    /// The functions that split a text into a list of its parts or its lines, each with the one that does so in a loop.
    splits: HashMap<usize, usize>,
}

impl Fused {
    /// Finds the functions that only give what they work out, and call no others.
    fn find_safe(&mut self, functions: &[Function]) {
        self.safe = vec![None; functions.len()];
        loop {
            let mut found = false;
            for (at, function) in functions.iter().enumerate() {
                if self.safe[at].is_none() && self.is_safe_function(function) {
                    let mut sees = false;
                    each_in(&function.body, &mut |node| sees |= self.sees_changes(node));
                    self.safe[at] = Some(sees);
                    found = true;
                }
            }
            if !found {
                return;
            }
        }
    }

    fn is_safe_function(&self, function: &Function) -> bool {
        let Some((Statement::Return(Some(value)), before)) = function.body.split_last() else {
            return false;
        };

        !function.asynchronous
            && function.yields.is_none()
            && self.works_out(value, &[], false)
            && before.iter().all(|statement| match statement {
                Statement::Line(_) => true,
                Statement::Set(local, value) => local.0 >= function.parameters && self.works_out(value, &[], false),
                _ => false,
            })
    }

    /// Whether working the expression out changes nothing, in a turn that has not reached the end of the lists in
    /// `reads`, whose index is the local beside each. It can't throw either, unless it `may_throw`.
    fn works_out(&self, expression: &Expression, reads: &[(Local, Local)], may_throw: bool) -> bool {
        let works_out = |expression: &Expression| self.works_out(expression, reads, may_throw);
        is_safe_where(expression, &|expression| match expression {
            Expression::Index(list, index, _) => {
                let is_there = match (without_site(list), without_site(index)) {
                    (Expression::Local(list), Expression::Local(index)) => reads.contains(&(*list, *index)),
                    (Expression::Local(list), index) => {
                        reads.iter().any(|(read, at)| read == list && *index == from_end(*read, *at))
                    }
                    _ => false,
                };

                is_there || (may_throw && works_out(list) && works_out(index))
            }
            Expression::Lookup(table, key, Type::Int | Type::Text, _) => works_out(table) && works_out(key),
            Expression::Assign(local, value) => reads.iter().all(|(_, index)| index != local) && works_out(value),
            Expression::Call(function, given) => {
                let is_known = self.safe.get(function.0).is_some_and(Option::is_some)
                    || (may_throw && self.quiet.get(function.0) == Some(&true));

                is_known && given.iter().all(works_out)
            }
            Expression::Field(..) => is_set(expression, &self.unset),
            Expression::Runtime("sharp_mb_strlen", _, given) => given.iter().all(works_out),
            Expression::Binary(_, kind, ..) => may_throw && !kind.is_counted(),
            Expression::Unary(_, value) | Expression::FloatToInt(value) => may_throw && works_out(value),
            _ => false,
        })
    }

    /// Whether the function runs to its end unless something throws, and only works out what it gives.
    fn only_works_out(&self, function: &Function) -> bool {
        !function.asynchronous
            && function.yields.is_none()
            && function.body.split_last().is_some_and(|(last, before)| {
                matches!(last, Statement::Return(Some(value)) if self.works_out(value, &[], true))
                    && self.are_worked_out(before, function.parameters)
            })
    }

    fn are_worked_out(&self, statements: &[Statement], parameters: usize) -> bool {
        let works_out = |value: &Expression| self.works_out(value, &[], true);
        let are_worked_out = |statements: &[Statement]| self.are_worked_out(statements, parameters);
        statements.iter().all(|statement| match statement {
            Statement::Line(_) => true,
            Statement::Set(local, value) => parameters <= local.0 && (is_new(value) || works_out(value)),
            Statement::Append(Place::Local(list), value) => parameters <= list.0 && works_out(value),
            Statement::Evaluate(value) => match without_site(value) {
                Expression::Assign(local, value) => parameters <= local.0 && works_out(value),
                Expression::Mutate(symbol, place, ..) => {
                    symbol.starts_with(FIT) && matches!(**place, Place::Local(list) if parameters <= list.0)
                }
                _ => false,
            },
            Statement::If { condition, then, otherwise } => {
                works_out(condition) && are_worked_out(then) && are_worked_out(otherwise)
            }
            Statement::Loop { condition, body, step, .. } => {
                works_out(condition) && are_worked_out(body) && are_worked_out(step)
            }
            _ => false,
        })
    }

    /// Whether the node reads a field that some code writes.
    fn sees_changes(&self, node: Node<'_>) -> bool {
        match node {
            Node::Expression(Expression::Field(_, class, field)) => {
                self.written.last().is_none_or(|written| written.contains(&(class.0, *field)))
            }
            Node::Expression(Expression::Call(function, _)) => {
                self.safe.get(function.0).copied().flatten().unwrap_or(true)
            }
            _ => false,
        }
    }

    /// Whether some of the statements may write a field.
    fn writes(&self, statements: &[Statement]) -> bool {
        let mut writes = false;
        each_in(statements, &mut |node| {
            writes |= match node {
                Node::Expression(Expression::Call(function, _) | Expression::New(_, function, _)) => {
                    // The last is what any code can write, and a function written here is after it.
                    function.0 + 1 >= self.written.len() || !self.written[function.0].is_empty()
                }
                Node::Expression(Expression::Invoke(..) | Expression::SetField(..)) => true,
                Node::Expression(
                    Expression::Mutate(_, place, ..)
                    | Expression::Put(place, ..)
                    | Expression::Remove(place, ..)
                    | Expression::SetElement(place, ..),
                ) => !is_local(place),
                Node::Statement(Statement::Append(place, _) | Statement::Clear(place)) => !is_local(place),
                _ => false,
            };
        });

        writes
    }

    fn maker(&self, function: &Function) -> Option<Maker> {
        self.maker_where(function, false).or_else(|| self.maker_where(function, true))
    }

    fn maker_where(&self, function: &Function, throws: bool) -> Option<Maker> {
        if function.asynchronous || function.yields.is_some() {
            return None;
        }
        let mut statements = function.body.iter().filter(|statement| !matches!(statement, Statement::Line(_))).rev();
        let Some(Statement::Return(Some(Expression::Local(list)))) = statements.next() else {
            return None;
        };
        if list.0 < function.parameters || !matches!(function.locals[list.0], Type::List(_)) {
            return None;
        }
        let mut ends = statements.next()?;
        if fits(ends, *list) {
            ends = statements.next()?;
        }
        let Statement::Loop { condition, body, step, test_first: true } = ends else {
            return None;
        };
        let (index, reads, pairs, body) = if let Some((place, list, turn)) = cut(condition, body, step) {
            (place, vec![list], Vec::new(), turn)
        } else {
            let index = advanced(step)?;
            let mut reads = Vec::new();
            if !bounds(condition, index, &mut reads) {
                return None;
            }
            let pairs = reads.iter().map(|read| (*read, index)).collect();

            (index, reads, pairs, body.as_slice())
        };
        if reads.iter().any(|read| read.0 >= function.parameters) {
            return None;
        }
        let cuts = pairs.is_empty();
        let (mut begins, mut made) = (false, false);
        for statement in statements {
            match statement {
                Statement::Set(local, value) if local == list => made = is_new(value),
                Statement::Set(local, Expression::Int(0)) if *local == index => begins = true,
                Statement::Set(local, _) if *local == index && cuts => begins = true,
                Statement::If { then, .. } if cuts && matches!(then.as_slice(), [Statement::Throw(_)]) => {}
                Statement::Set(local, value)
                    if local.0 >= function.parameters && self.works_out(value, &[], throws) => {}
                _ => return None,
            }
        }
        let mut changed = false;
        let mut names = 0;
        let mut sees_changes = false;
        each_in(&function.body, &mut |node| {
            each_written(node, &mut |local| changed |= local.0 < function.parameters);
            each_named(node, &mut |local| names += usize::from(local == *list));
            sees_changes |= self.sees_changes(node);
        });
        let fitted = usize::from(function.body.iter().any(|statement| fits(statement, *list)));
        let given = self.gives(body, *list, (index, &pairs), throws)?;

        // Where it is made, where a value goes to it, and where it is given back.
        (begins && made && !changed && names == 3 + fitted).then_some(Maker {
            list: *list,
            reads,
            leaves_out: given == Gives::Some,
            sees_changes,
            throws,
            of: None,
        })
    }

    /// Whether the statements add one value to the list as the last thing they do, in every turn or in some.
    fn gives(
        &self,
        body: &[Statement],
        list: Local,
        (index, reads): (Local, &[(Local, Local)]),
        throws: bool,
    ) -> Option<Gives> {
        let (adds, before) = body.split_last()?;
        let sets = |statement: &Statement| match statement {
            Statement::Line(_) => true,
            Statement::Set(local, value) => {
                *local != list
                    && *local != index
                    && !reads.iter().any(|(read, _)| read == local)
                    && self.works_out(value, reads, throws)
            }
            _ => false,
        };
        if !before.iter().all(sets) {
            return None;
        }
        match adds {
            Statement::Append(Place::Local(into), value) if *into == list => {
                if matches!(without_site(value), Expression::Mutate(..)) {
                    return before.is_empty().then_some(Gives::Each);
                }
                let is_safe = match literal(value) {
                    Some((_, parts)) => parts.iter().all(|(_, part)| self.works_out(part, reads, throws)),
                    None => self.works_out(value, reads, throws),
                };

                is_safe.then_some(Gives::Each)
            }
            Statement::If { condition, then, otherwise }
                if otherwise.is_empty() && self.works_out(condition, reads, throws) =>
            {
                self.gives(then, list, (index, reads), throws).map(|_| Gives::Some)
            }
            _ => None,
        }
    }

    /// The functions that join the texts of a list one by one.
    fn loops(&mut self, functions: &mut Vec<Function>) -> [usize; 2] {
        *self.loops.get_or_insert_with(|| {
            [false, true].map(|is_empty| {
                functions.push(joining(is_empty));
                self.makers.push(None);
                self.safe.push(None);

                functions.len() - 1
            })
        })
    }

    /// The function that gives the values of the type in a list, last first.
    fn last_first(&mut self, list: Type, each: Type, functions: &mut Vec<Function>) -> FunctionId {
        let id = *self.reversed.entry((list, each)).or_insert_with(|| {
            functions.push(reversing(list, each));
            self.safe.push(None);

            functions.len() - 1
        });
        if id == self.makers.len() {
            self.makers.push(self.maker(&functions[id]));
        }

        FunctionId(id)
    }

    /// Has each loop that alone reads a reversed list call the function that gives its values, which joins with it.
    fn reverses(&mut self, function: &mut Function, functions: &mut Vec<Function>) {
        let mut names: HashMap<Local, usize> = HashMap::default();
        each_in(&function.body, &mut |node| {
            each_named(node, &mut |local| *names.entry(local).or_default() += 1);
        });
        let kinds = &function.locals;
        in_blocks(&mut function.body, &mut |statements| {
            for at in 0..statements.len() {
                let (before, after) = statements.split_at_mut(at + 1);
                let Statement::Set(held, value) = &mut before[at] else {
                    continue;
                };
                if held.0 < function.parameters
                    || reversed(value).is_none()
                    || read_after(after, *held, &names).is_none()
                {
                    continue;
                }
                if let (Some(each), Some(given)) = (read_as(after, *held), reversed(value).cloned()) {
                    *value = Expression::Call(self.last_first(kinds[held.0], each, functions), vec![given]);
                }
            }
        });
    }

    /// The function that counts the values of a list of the type one by one.
    fn counts(&mut self, list: Type, functions: &mut Vec<Function>) -> usize {
        *self.counts.entry(list).or_insert_with(|| {
            functions.push(counting(list));
            self.makers.push(None);
            self.safe.push(None);

            functions.len() - 1
        })
    }

    /// The function that works out the values of the list `function` takes at `place` where it reads them, and takes
    /// what `maker` does in place of the list.
    fn of(
        &mut self,
        (function, place, maker): (usize, usize, usize),
        functions: &mut Vec<Function>,
    ) -> Option<FunctionId> {
        if let Some(known) = self.joined.get(&(function, place, maker)) {
            return *known;
        }
        let throws = self.makers[maker].as_ref().is_some_and(|maker| maker.throws);
        let made = if throws && !self.only_works_out(&functions[function]) {
            None
        } else {
            self.join(&functions[function], place, maker, functions)
        };
        let id = made.map(|made| {
            let id = functions.len();
            let found = self.maker(&made);
            self.safe.push(None);
            if !throws {
                self.makers.push(found);
                functions.push(made);

                return FunctionId(id);
            }
            let more = functions[maker].parameters;
            let both = trying(&made, id, (function, place), (maker, more));
            self.makers.extend([None, found.map(|found| Maker { throws: true, of: Some(id), ..found })]);
            self.safe.push(None);
            functions.extend([made, both]);

            FunctionId(id + 1)
        });
        self.joined.insert((function, place, maker), id);

        id
    }

    fn join(&self, reader: &Function, place: usize, maker: usize, functions: &[Function]) -> Option<Function> {
        if reader.asynchronous || reader.yields.is_some() || !matches!(reader.locals[place], Type::List(_)) {
            return None;
        }
        let made = &functions[maker];
        let more = made.parameters;
        let mut function = reader.clone();
        function.parameters = reader.parameters - 1 + more;
        function.locals.splice(place..=place, made.locals[..more].iter().copied());
        function.locals.push(reader.locals[place]);
        let list = Local(function.locals.len() - 1);
        walk::statements(&mut function.body, &mut Taken { place, more, list });
        let given = (place..place + more).map(|parameter| Expression::Local(Local(parameter))).collect();
        function.body.insert(0, Statement::Set(list, Expression::Call(FunctionId(maker), given)));

        if !self.joins(&mut function, functions, true) {
            return None;
        }
        name_once(&mut function);

        Some(function)
    }

    /// Has one loop of the function work out what it reads, which `may_throw`, and gives whether one does.
    fn joins(&self, function: &mut Function, functions: &[Function], may_throw: bool) -> bool {
        let mut names: HashMap<Local, usize> = HashMap::default();
        let mut calls = false;
        each_in(&function.body, &mut |node| {
            each_named(node, &mut |local| *names.entry(local).or_default() += 1);
            calls |= matches!(node, Node::Expression(call) if self.source_of(call).is_some());
        });
        if !calls {
            return false;
        }
        let mut body = std::mem::take(&mut function.body);
        let joined = self.joins_in(&mut body, function, &names, (functions, may_throw));
        function.body = body;

        joined
    }

    /// What makes the list that the value is, and what that is given.
    fn source_of(&self, value: &Expression) -> Option<(usize, Vec<Expression>)> {
        let Expression::Call(called, given) = without_site(value) else {
            return None;
        };
        if self.is_maker(*called) {
            return Some((called.0, given.clone()));
        }
        let splits = *self.splits.get(&called.0)?;
        match given.as_slice() {
            [_] => Some((splits, given.clone())),
            [text, delimiter, limit] => {
                let is_plain = matches!(without_site(delimiter), Expression::Text(delimiter) if !delimiter.is_empty())
                    && *without_site(limit) == Expression::Int(0);

                is_plain.then(|| (splits, vec![text.clone(), delimiter.clone()]))
            }
            _ => None,
        }
    }

    fn is_maker(&self, function: FunctionId) -> bool {
        self.makers.get(function.0).is_some_and(Option::is_some)
    }

    fn joins_in(
        &self,
        list: &mut Vec<Statement>,
        function: &mut Function,
        names: &HashMap<Local, usize>,
        (functions, may_throw): (&[Function], bool),
    ) -> bool {
        for at in 0..list.len() {
            if self.joins_at(list, at, function, names, (functions, may_throw)) {
                return true;
            }
            let inside = match &mut list[at] {
                Statement::If { then, otherwise, .. } => {
                    self.joins_in(then, function, names, (functions, may_throw))
                        || self.joins_in(otherwise, function, names, (functions, may_throw))
                }
                Statement::Loop { body, .. } => self.joins_in(body, function, names, (functions, may_throw)),
                Statement::Try { body, catches, finally } => {
                    self.joins_in(body, function, names, (functions, may_throw))
                        || catches
                            .iter_mut()
                            .any(|catch| self.joins_in(&mut catch.body, function, names, (functions, may_throw)))
                        || self.joins_in(finally, function, names, (functions, may_throw))
                }
                _ => false,
            };
            if inside {
                return true;
            }
        }

        false
    }

    /// Joins the loop that reads the list which the statement `at` makes with the one that makes it.
    fn joins_at(
        &self,
        list: &mut Vec<Statement>,
        at: usize,
        function: &mut Function,
        names: &HashMap<Local, usize>,
        (functions, may_throw): (&[Function], bool),
    ) -> bool {
        let Statement::Set(held, value) = &list[at] else {
            return false;
        };
        let held = *held;
        let Some((called, _)) = self.source_of(value) else {
            return false;
        };
        let Some(maker) = self.makers[called].as_ref().filter(|maker| may_throw || !maker.throws) else {
            return false;
        };
        let Some(read) = read_after(&list[at + 1..], held, names) else {
            return false;
        };
        let end = at + 1 + read.after;
        let Statement::Loop { body, .. } = &list[end] else {
            return false;
        };
        if held.0 < function.parameters || maker.sees_changes && self.writes(body) {
            return false;
        }
        let made = &functions[maker.of.unwrap_or(called)];
        let first = function.locals.len();
        function.locals.extend(&made.locals);
        let mut own = made.body.clone();
        walk::statements(&mut own, &mut Moved(first));
        let result = Local(first + maker.list.0);
        let source = Local(first + maker.reads[0].0);
        let is_text = function.locals[source.0] == Type::Text;

        // The turn of the loop goes where the list was given a value.
        let Statement::Loop { body, .. } = &mut list[end] else {
            return false;
        };
        let mut turn = std::mem::take(body);
        let Statement::Set(each, _) = turn.remove(read.at) else {
            return false;
        };
        // A value nothing reads is not worked out, as no code can tell.
        let is_read = names.get(&each) != Some(&1);
        let held = |mut value| {
            if !is_read {
                // A run is cut in each turn, which moves the place on.
                let changes = maker.throws || matches!(without_site(&value), Expression::Mutate(..));

                return (changes && !self.works_out(&value, &[], false)).then_some(Statement::Evaluate(value));
            }
            // The run of the turn before, where its memory can go to this one.
            if let Expression::Mutate(symbol, _, given, _) = &mut value
                && PARTS.iter().any(|part| symbol.starts_with(part))
                && let Some(last) = given.last_mut()
            {
                *last = Expression::Local(each);
            }

            Some(Statement::Set(each, value))
        };
        let mut before = Vec::new();
        let mut joined = None;
        for statement in own {
            match statement {
                Statement::Loop { condition, mut body, step, test_first } => {
                    put_turn(&mut body, result, &held, &mut turn);
                    if is_text {
                        cut_again(&mut body);
                    }
                    joined = Some(Statement::Loop { condition, body, step, test_first });
                }
                Statement::Set(local, value) if local != result => before.push(Statement::Set(local, value)),
                throws @ Statement::If { .. } => before.push(throws),
                _ => {}
            }
        }
        let Some(joined) = joined else {
            return false;
        };
        list[end] = joined;
        // A list that takes as many values as the other one had takes at most as many as that was made from.
        if let Some(room) = read.room
            && let Statement::Set(filled, value) = &mut list[at + 1 + room]
        {
            let filled = *filled;
            if let (true, Type::List(element)) = (is_text, function.locals[filled.0]) {
                // How many parts a text has is not known ahead. The first few lie in the object of their list, which
                // the one empty list of the program makes as the first one comes.
                *value = Expression::Fixed(element, Vec::new());
            } else if let Expression::Runtime(symbol, _, given) = value {
                *given = vec![Expression::Count(Box::new(Expression::Local(source)))];
                if maker.leaves_out
                    && let Some((most, fit)) = trimmed(symbol)
                {
                    *symbol = most;
                    let place = Box::new(Place::Local(filled));
                    list.insert(end + 1, Statement::Evaluate(Expression::Mutate(fit, place, Vec::new(), None)));
                }
            }
        }
        let Statement::Set(_, value) = list.remove(at) else {
            return false;
        };
        if let Some((_, given)) = self.source_of(&value) {
            let given = given.into_iter().enumerate().map(|(place, given)| Statement::Set(Local(first + place), given));
            let start: Vec<_> = given.chain(before).collect();
            list.splice(at..at, start);
        }

        true
    }
}

/// The place, the list and the rest of the turn of a loop that cuts a run of the list in each turn.
fn cut<'body>(
    condition: &Expression,
    body: &'body [Statement],
    step: &[Statement],
) -> Option<(Local, Local, &'body [Statement])> {
    let Expression::Binary(Binary::GreaterOrEqual, Type::Int, place, end) = without_site(condition) else {
        return None;
    };
    let (Expression::Local(place), Expression::Int(0), []) = (without_site(place), without_site(end), step) else {
        return None;
    };
    let (first, rest) = body.split_first()?;
    let (cuts, rest) = match first {
        Statement::Append(_, value) => (value, body),
        Statement::Set(_, value) => (value, rest),
        _ => return None,
    };
    let Expression::Mutate(symbol, at, given, _) = without_site(cuts) else {
        return None;
    };
    let Some(Expression::Local(list)) = given.first().map(without_site) else {
        return None;
    };
    let cuts = PARTS.iter().any(|part| symbol.starts_with(part)) || SPLITS.iter().any(|(.., part)| symbol == part);
    let cuts = cuts && **at == Place::Local(*place);

    cuts.then_some((*place, *list, rest))
}

/// The names of the library's functions that split a text into a list, and what gives one part after another.
const SPLITS: [(&[u8], usize, &str); 2] =
    [(b"StringMembers::split", 3, "sharp_text_next_part"), (b"StringMembers::lines", 1, "sharp_text_next_line")];

/// The function that splits a text, its first parameter, at each delimiter or line end as `function` does, in a loop.
fn splitting(function: &Function) -> Option<Function> {
    let (_, _, symbol) =
        *SPLITS.iter().find(|(name, count, _)| function.name.ends_with(name) && function.parameters == *count)?;
    let list = Type::List(Element::Counted);
    let parameters = if function.parameters == 1 { 1 } else { 2 };
    let (made, place) = (Local(parameters), Local(parameters + 1));
    let given = (0..parameters).map(read).chain([Expression::Null(Type::Text)]).collect();
    let part = Expression::Mutate(symbol, Box::new(Place::Local(place)), given, Some(Type::Text));
    let mut locals = vec![Type::Text; parameters];
    locals.extend([list, Type::Int]);
    let begin = Statement::Set(place, Expression::Int(0));

    Some(cuts_in_turns(function.name.clone(), (parameters, locals, list), vec![begin], (made, place, part)))
}

/// The function that adds what `part` cuts to the list `made` until the place is below 0, after what `begins` it.
fn cuts_in_turns(
    name: Vec<u8>,
    (parameters, locals, returns): (usize, Vec<Type>, Type),
    begins: Vec<Statement>,
    (made, place, part): (Local, Local, Expression),
) -> Function {
    let at = Box::new(Expression::Local(place));
    let mut body = begins;
    body.extend([
        Statement::Set(made, Expression::List(Element::Counted, Vec::new())),
        Statement::Loop {
            condition: Expression::Binary(Binary::GreaterOrEqual, Type::Int, at, Box::new(Expression::Int(0))),
            body: vec![Statement::Append(Place::Local(made), part)],
            step: Vec::new(),
            test_first: true,
        },
        Statement::Return(Some(Expression::Local(made))),
    ]);

    Function { name, parameters, locals, returns: Some(returns), asynchronous: false, yields: None, body }
}

/// The function that gives the runs `function` does, one after another in a loop, where that cuts a list into them.
fn cutting(function: &Function, functions: &[Function]) -> Option<Function> {
    let ([Type::List(element), Type::Int], Some(runs)) = (&function.locals[..function.parameters], function.returns)
    else {
        return None;
    };
    let statements: Vec<_> =
        function.body.iter().filter(|statement| !matches!(statement, Statement::Line(_))).collect();
    let (throws, least, symbol) = match statements.as_slice() {
        [Statement::Return(Some(value))] => {
            let Expression::Conditional(is_less, throws, cuts) = without_site(value) else {
                return None;
            };
            let Expression::Runtime(symbol, _, given) = without_site(cuts) else {
                return None;
            };
            let Expression::Throw(exception, _) = without_site(throws) else {
                return None;
            };
            let chunks =
                symbol.starts_with("sharp_list_chunk_") && is_below_one(is_less) && *given == [read(0), read(1)];
            let throws = Statement::If {
                condition: is_less.as_ref().clone(),
                then: vec![Statement::Throw(exception.as_ref().clone())],
                otherwise: Vec::new(),
            };
            let next = match element {
                Element::Word => "sharp_list_next_chunk_words",
                Element::Byte => "sharp_list_next_chunk_bytes",
                Element::Counted => "sharp_list_next_chunk_references",
                _ => return None,
            };
            if !chunks {
                return None;
            }

            (throws, Expression::Int(1), next)
        }
        [
            throws @ Statement::If { condition: is_less, then, otherwise },
            Statement::Set(made, value),
            Statement::Set(at, Expression::Int(0)),
            Statement::Loop { condition, body, step, test_first: true },
            Statement::Return(Some(Expression::Local(given))),
        ] => {
            let end = Expression::Binary(Binary::Add, Type::Int, Box::new(Expression::Local(*at)), Box::new(read(1)));
            let is_end = |value: &Expression| *without_site(value) == end;
            let ends = matches!(without_site(condition), Expression::Binary(Binary::LessOrEqual, Type::Int, one, two)
                if is_end(one) && *without_site(two) == Expression::Count(Box::new(read(0))));
            let turn: Vec<_> = body.iter().filter(|statement| !matches!(statement, Statement::Line(_))).collect();
            let [Statement::Append(Place::Local(into), slice)] = turn.as_slice() else {
                return None;
            };
            let Expression::Call(called, parts) = without_site(slice) else {
                return None;
            };
            let slices = matches!(functions[called.0].body.last(), Some(Statement::Return(Some(value)))
                if matches!(without_site(value), Expression::Runtime(symbol, ..) if symbol.starts_with("sharp_list_slice_")));
            let of = matches!(parts.as_slice(), [list, from, Expression::Some(to)]
                if *without_site(list) == read(0) && *without_site(from) == Expression::Local(*at) && is_end(to));
            let next_start = advanced(step);
            let is_list = is_new(value) && made == given && made == into && next_start == Some(*at);
            let is_checked = is_below_one(is_less) && matches!(then.as_slice(), [Statement::Throw(_)]);
            let next = match element {
                Element::Word => "sharp_list_next_window_words",
                Element::Byte => "sharp_list_next_window_bytes",
                Element::Counted => "sharp_list_next_window_references",
                _ => return None,
            };
            if !(ends && slices && of && is_list && is_checked && otherwise.is_empty()) {
                return None;
            }

            ((*throws).clone(), read(1), next)
        }
        _ => return None,
    };
    let (made, place) = (Local(2), Local(3));
    let count = Box::new(Expression::Count(Box::new(read(0))));
    let is_short = Box::new(Expression::Binary(Binary::Less, Type::Int, count, Box::new(least)));
    let begin = Expression::Conditional(is_short, Box::new(Expression::Int(-1)), Box::new(Expression::Int(0)));
    let given = vec![read(0), read(1), Expression::Null(Type::List(*element))];
    let run = Expression::Mutate(symbol, Box::new(Place::Local(place)), given, Some(Type::List(*element)));
    let locals = vec![Type::List(*element), Type::Int, runs, Type::Int];
    let begins = vec![throws, Statement::Set(place, begin)];

    Some(cuts_in_turns(function.name.clone(), (2, locals, runs), begins, (made, place, run)))
}

/// Whether the expression asks if the second parameter is below 1.
fn is_below_one(value: &Expression) -> bool {
    matches!(without_site(value), Expression::Binary(Binary::Less, Type::Int, size, one)
        if *without_site(size) == read(1) && *without_site(one) == Expression::Int(1))
}

/// The function that runs `made`, whose number is `id`, and where that throws, the two it is written from: the one that
/// takes a list at a place, and the one that makes that list of so many parameters.
fn trying(made: &Function, id: usize, (reader, place): (usize, usize), (maker, more): (usize, usize)) -> Function {
    let given: Vec<Expression> = (0..made.parameters).map(read).collect();
    let mut apart = given.clone();
    let list = apart.splice(place..place + more, [Expression::Null(Type::Object)]).collect();
    apart[place] = Expression::Call(FunctionId(maker), list);
    let calls = |function, given| Statement::Return(Some(Expression::Call(FunctionId(function), given)));
    let caught = Catch { types: Vec::new(), local: None, body: vec![calls(reader, apart)] };

    Function {
        name: made.name.clone(),
        parameters: made.parameters,
        locals: made.locals[..made.parameters].to_vec(),
        returns: made.returns,
        asynchronous: false,
        yields: None,
        body: vec![Statement::Try { body: vec![calls(id, given)], catches: vec![caught], finally: Vec::new() }],
    }
}

fn read(local: usize) -> Expression {
    Expression::Local(Local(local))
}

/// A loop over the list that is the first local, whose place is the local `at`.
fn over_list(at: usize, body: Vec<Statement>) -> Statement {
    let count = Expression::Count(Box::new(read(0)));
    let next = Expression::Binary(Binary::Add, Type::Int, Box::new(read(at)), Box::new(Expression::Int(1)));

    Statement::Loop {
        condition: Expression::Binary(Binary::Less, Type::Int, Box::new(read(at)), Box::new(count)),
        body,
        step: vec![Statement::Set(Local(at), next)],
        test_first: true,
    }
}

/// Reads each parameter that nothing writes in place of a local that only holds it.
fn name_once(function: &mut Function) {
    let mut writes: HashMap<Local, usize> = HashMap::default();
    each_in(&function.body, &mut |node| {
        each_written(node, &mut |local| *writes.entry(local).or_default() += 1);
    });
    let parameters = function.parameters;
    let mut held: HashMap<Local, Local> = HashMap::default();
    function.body.retain(|statement| {
        if let Statement::Set(local, Expression::Local(parameter)) = statement
            && parameter.0 < parameters
            && local.0 >= parameters
            && !writes.contains_key(parameter)
            && writes.get(local) == Some(&1)
        {
            held.insert(*local, *parameter);
            return false;
        }

        true
    });
    walk::statements(&mut function.body, &mut Named(held));
}

/// Names each of these locals as the one beside it.
struct Named(HashMap<Local, Local>);

impl Change for Named {
    fn local(&mut self, local: &mut Local) {
        if let Some(name) = self.0.get(local) {
            *local = *name;
        }
    }
}

/// The place that is as far from the end of the list as the index is from its start.
fn from_end(list: Local, index: Local) -> Expression {
    let less = |from, by| Expression::Binary(Binary::Subtract, Type::Int, Box::new(from), Box::new(by));
    let end = less(Expression::Count(Box::new(Expression::Local(list))), Expression::Int(1));

    less(end, Expression::Local(index))
}

/// The list whose values the expression gives last first.
fn reversed(value: &Expression) -> Option<&Expression> {
    match without_site(value) {
        Expression::Runtime(symbol, _, given) if symbol.starts_with("sharp_list_reversed_") => given.first(),
        _ => None,
    }
}

/// The type the statements read the list's values as.
fn read_as(statements: &[Statement], held: Local) -> Option<Type> {
    let mut found = None;
    each_in(statements, &mut |node| {
        if let Node::Expression(Expression::Index(list, _, kind)) = node
            && *without_site(list) == Expression::Local(held)
        {
            found.get_or_insert(*kind);
        }
    });

    found
}

/// Has `change` change the statements, and those in each of them.
pub(super) fn in_blocks(statements: &mut Vec<Statement>, change: &mut dyn FnMut(&mut Vec<Statement>)) {
    change(statements);
    for statement in statements {
        match statement {
            Statement::If { then, otherwise, .. } => {
                in_blocks(then, change);
                in_blocks(otherwise, change);
            }
            Statement::Loop { body, .. } => in_blocks(body, change),
            Statement::Try { body, catches, finally } => {
                in_blocks(body, change);
                for catch in catches {
                    in_blocks(&mut catch.body, change);
                }
                in_blocks(finally, change);
            }
            _ => {}
        }
    }
}

/// The function that gives the values of its argument, last first.
fn reversing(list: Type, each: Type) -> Function {
    let (made, at) = (1, 2);
    let element = if let Type::List(element) = list { element } else { Element::Word };
    let value = Expression::Index(Box::new(read(0)), Box::new(from_end(Local(0), Local(at))), each);

    Function {
        name: b"ListMembers::reversed".to_vec(),
        parameters: 1,
        locals: vec![list, list, Type::Int],
        returns: Some(list),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::Set(Local(made), Expression::List(element, Vec::new())),
            Statement::Set(Local(at), Expression::Int(0)),
            over_list(at, vec![Statement::Append(Place::Local(Local(made)), value)]),
            Statement::Return(Some(read(made))),
        ],
    }
}

/// The function that joins the texts of its first argument, with its second one between them unless that `is_empty`.
fn joining(is_empty: bool) -> Function {
    let (text, begun, at, each) = (2, 3, 4, 5);
    let add = |part: usize| Statement::Set(Local(text), Expression::Join(vec![read(text), read(part)]));
    let value = Expression::Index(Box::new(read(0)), Box::new(read(at)), Type::Text);
    let mut turn = vec![Statement::Set(Local(each), value)];
    if !is_empty {
        turn.push(Statement::If { condition: read(begun), then: vec![add(1)], otherwise: Vec::new() });
        turn.push(Statement::Set(Local(begun), Expression::Bool(true)));
    }
    turn.push(add(each));

    Function {
        name: b"ListMembers::join".to_vec(),
        parameters: 2,
        locals: vec![Type::List(Element::Counted), Type::Text, Type::Text, Type::Bool, Type::Int, Type::Text],
        returns: Some(Type::Text),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::Set(Local(text), Expression::Text(Vec::new())),
            Statement::Set(Local(begun), Expression::Bool(false)),
            Statement::Set(Local(at), Expression::Int(0)),
            over_list(at, turn),
            Statement::Return(Some(read(text))),
        ],
    }
}

/// The function that counts the values of its argument, and does nothing with one.
fn counting(list: Type) -> Function {
    let (count, at, each) = (1, 2, 3);
    let more = Expression::Binary(Binary::Add, Type::Int, Box::new(read(count)), Box::new(Expression::Int(1)));
    let turn = vec![
        Statement::Set(Local(each), Expression::Index(Box::new(read(0)), Box::new(read(at)), Type::Int)),
        Statement::Set(Local(count), more),
    ];

    Function {
        name: b"List::count".to_vec(),
        parameters: 1,
        locals: vec![list, Type::Int, Type::Int, Type::Int],
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::Set(Local(count), Expression::Int(0)),
            Statement::Set(Local(at), Expression::Int(0)),
            over_list(at, turn),
            Statement::Return(Some(read(count))),
        ],
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Gives {
    Each,
    Some,
}

fn is_local(place: &Place) -> bool {
    match place {
        Place::Local(_) => true,
        Place::Field(..) => false,
        Place::Element(outer, _) => is_local(outer),
    }
}

/// Whether the statement gives back the room the list did not take.
fn fits(statement: &Statement, list: Local) -> bool {
    matches!(statement, Statement::Evaluate(value)
        if matches!(without_site(value), Expression::Mutate(symbol, place, ..)
            if symbol.starts_with(FIT) && **place == Place::Local(list)))
}

/// Whether the expression makes a list with nothing in it.
fn is_new(value: &Expression) -> bool {
    match without_site(value) {
        Expression::List(_, values) | Expression::Fixed(_, values) => values.is_empty(),
        Expression::Runtime(symbol, ..) => symbol.starts_with(ROOM) || symbol.starts_with(MOST),
        _ => false,
    }
}

/// The names that make a list with room for the most values it may take, and that give back what it did not take.
fn trimmed(symbol: &str) -> Option<(&'static str, &'static str)> {
    Some(match symbol.strip_prefix(ROOM)? {
        "words" => ("sharp_list_most_words", "sharp_list_fit_words"),
        "bytes" => ("sharp_list_most_bytes", "sharp_list_fit_bytes"),
        "references" => ("sharp_list_most_references", "sharp_list_fit_references"),
        "mixed" => ("sharp_list_most_mixed", "sharp_list_fit_mixed"),
        _ => return None,
    })
}

/// The local a loop's step adds 1 to, where it does nothing else.
fn advanced(step: &[Statement]) -> Option<Local> {
    let [step] = step else {
        return None;
    };
    let (local, value) = match step {
        Statement::Set(local, value) => (*local, value),
        Statement::Evaluate(value) => match without_site(value) {
            Expression::Assign(local, value) => (*local, value.as_ref()),
            _ => return None,
        },
        _ => return None,
    };
    let Expression::Binary(Binary::Add, Type::Int, from, by) = without_site(value) else {
        return None;
    };

    (*without_site(from) == Expression::Local(local) && *without_site(by) == Expression::Int(1)).then_some(local)
}

/// Whether the condition only asks that the index is below the count of each list it adds to `lists`.
fn bounds(condition: &Expression, index: Local, lists: &mut Vec<Local>) -> bool {
    match without_site(condition) {
        Expression::And(one, two) => bounds(one, index, lists) && bounds(two, index, lists),
        Expression::Binary(Binary::Less, Type::Int, at, count) => {
            if *without_site(at) == Expression::Local(index)
                && let Expression::Count(list) = without_site(count)
                && let Expression::Local(list) = without_site(list)
            {
                lists.push(*list);
                return true;
            }

            false
        }
        _ => false,
    }
}

/// Where the loop that alone reads a list stands after the statement that makes it.
struct Read {
    after: usize,
    /// The statement that makes a list with as much room as that one has values.
    room: Option<usize>,
    /// The statement of the turn that reads the value.
    at: usize,
}

/// The loop that reads the list and does nothing else with it, where only statements come before it that make no
/// difference to what the list holds.
fn read_after(statements: &[Statement], held: Local, names: &HashMap<Local, usize>) -> Option<Read> {
    let mut room = None;
    let mut begins = Vec::new();
    for (after, statement) in statements.iter().enumerate() {
        match statement {
            Statement::Line(_) => {}
            Statement::Set(local, Expression::Int(0)) => begins.push(*local),
            Statement::Set(_, value) if is_new(value) => {
                let mut reads = false;
                each(value, &mut |node| each_named(node, &mut |local| reads |= local == held));
                if reads {
                    let counts = matches!(without_site(value), Expression::Runtime(_, _, given)
                        if *given == [Expression::Count(Box::new(Expression::Local(held)))]);
                    if !counts || room.is_some() {
                        return None;
                    }
                    room = Some(after);
                }
            }
            Statement::Set(
                _,
                Expression::Float(_) | Expression::Bool(_) | Expression::Text(_) | Expression::Local(_),
            ) => {}
            Statement::Set(_, Expression::Table { entries, .. }) if entries.is_empty() => {}
            Statement::Loop { condition, body, step, test_first: true } => {
                let index = advanced(step)?;
                let mut lists = Vec::new();
                let walks = bounds(condition, index, &mut lists) && lists == [held] && begins.contains(&index);
                let at = body.iter().position(|statement| !matches!(statement, Statement::Line(_)))?;
                let reads = matches!(&body[at], Statement::Set(_, value)
                    if matches!(without_site(value), Expression::Index(list, place, _)
                        if *without_site(list) == Expression::Local(held)
                            && *without_site(place) == Expression::Local(index)));
                let mut inside = 0;
                each_statement(statement, &mut |node| {
                    each_named(node, &mut |local| inside += usize::from(local == index));
                });
                // The list is named where it is made, counted, and read, and the index where it begins and in the loop.
                let list = 3 + usize::from(room.is_some());
                let alone = names.get(&held) == Some(&list) && inside == 4 && names.get(&index) == Some(&5);

                return (walks && reads && alone).then_some(Read { after, room, at });
            }
            _ => return None,
        }
    }

    None
}

/// Runs the turn on the value where it went to the list.
fn put_turn(
    body: &mut Vec<Statement>,
    list: Local,
    held: &dyn Fn(Expression) -> Option<Statement>,
    turn: &mut Vec<Statement>,
) {
    match body.pop() {
        Some(Statement::Append(Place::Local(into), value)) if into == list => {
            body.extend(held(value));
            body.append(turn);
        }
        Some(Statement::If { condition, mut then, otherwise }) => {
            put_turn(&mut then, list, held, turn);
            body.push(Statement::If { condition, then, otherwise });
        }
        other => body.extend(other),
    }
}

/// Has a call that passes a new list to a function pass what the list is made from.
struct Calls<'program> {
    fused: &'program mut Fused,
    functions: &'program mut Vec<Function>,
}

impl Calls<'_> {
    /// Has the call pass what the list at the place is made from, where a function takes that, and gives how many places
    /// what it passes there now takes.
    fn passes(&mut self, called: &mut FunctionId, given: &mut Vec<Expression>, place: usize) -> usize {
        let is_join = place == 0 && given.len() == 2 && self.fused.joins.get(called.0) == Some(&true);
        let (maker, parts) = match reversed(&given[place]) {
            _ if let Some(source) = self.fused.source_of(&given[place]) => source,
            Some(list) => {
                let kind = self.functions[called.0].locals[place];
                let each = read_as(&self.functions[called.0].body, Local(place)).or(is_join.then_some(Type::Text));
                let (Some(each), parts) = (each, vec![list.clone()]) else {
                    return 1;
                };

                (self.fused.last_first(kind, each, self.functions).0, parts)
            }
            _ => return 1,
        };
        let reader = match given.as_slice() {
            [_, separator] if is_join => {
                let is_empty = matches!(without_site(separator), Expression::Text(text) if text.is_empty());

                self.fused.loops(self.functions)[usize::from(is_empty)]
            }
            _ => called.0,
        };
        let Some(joined) = self.fused.of((reader, place, maker), self.functions) else {
            return 1;
        };
        *called = joined;
        let count = parts.len();
        given.splice(place..=place, parts);

        count
    }
}

impl Change for Calls<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        if let Expression::Count(list) = found
            && let Expression::Call(maker, _) = without_site(list)
            && self.fused.is_maker(*maker)
        {
            let Some(kind) = self.functions[maker.0].returns else {
                return false;
            };
            let mut given = vec![list.as_ref().clone()];
            walk::expression(&mut given[0], self);
            let mut called = FunctionId(self.fused.counts(kind, self.functions));
            self.passes(&mut called, &mut given, 0);
            *found = Expression::Call(called, given);

            return true;
        }
        let Expression::Call(called, given) = found else {
            return false;
        };
        for given in given.iter_mut() {
            walk::expression(given, self);
        }
        let mut place = 0;
        while place < given.len() {
            place += self.passes(called, given, place);
        }

        true
    }
}

/// Moves each local of a function this many places on.
struct Moved(usize);

impl Change for Moved {
    fn local(&mut self, local: &mut Local) {
        local.0 += self.0;
    }
}

/// Names the locals of a function whose parameter at `place` became `more` of them, and reads that one from `list`.
struct Taken {
    place: usize,
    more: usize,
    list: Local,
}

impl Change for Taken {
    fn local(&mut self, local: &mut Local) {
        if local.0 == self.place {
            *local = self.list;
        } else if local.0 > self.place {
            local.0 = local.0 + self.more - 1;
        }
    }
}
