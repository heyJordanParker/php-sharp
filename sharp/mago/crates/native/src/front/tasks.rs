//! The natives of the standard library that run calls at once and wait, spec section 34: what `Async.parallel`,
//! `Clock.timeout` and `SystemClock.sleep` stand on. Each runs `Async` objects from one pause to the next.

use mago_names::binding::Binding;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::Call;
use mago_syntax::cst::CompositeString;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::StringPart;

use super::ASYNC;
use super::Body;
use super::Concrete;
use super::Front;
use super::Unsupported;
use super::function_of;
use super::tuple_type;
use crate::mir;
use crate::mir::Type;

fn read(local: usize) -> mir::Expression {
    mir::Expression::Local(mir::Local(local))
}

fn set(local: usize, value: mir::Expression) -> mir::Statement {
    mir::Statement::Set(mir::Local(local), value)
}

fn when(condition: mir::Expression, then: Vec<mir::Statement>) -> mir::Statement {
    mir::Statement::If { condition, then, otherwise: Vec::new() }
}

fn compare(operator: mir::Binary, left: mir::Expression, right: mir::Expression) -> mir::Expression {
    mir::Expression::Binary(operator, Type::Int, Box::new(left), Box::new(right))
}

/// Runs `body` with the local `index` at each number from 0 to before `count`.
fn each(index: usize, count: mir::Expression, body: Vec<mir::Statement>) -> [mir::Statement; 2] {
    let next = compare(mir::Binary::Add, read(index), mir::Expression::Int(1));
    let condition = compare(mir::Binary::Less, read(index), count);
    let turns = mir::Statement::Loop { condition, body, step: vec![set(index, next)], test_first: true };

    [set(index, mir::Expression::Int(0)), turns]
}

impl Front<'_, '_> {
    /// What a call of one of these natives of `Internal` gives, or none for any other native.
    pub(super) fn task_native(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        name: &[u8],
        arguments: &ArgumentList<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let taken: Vec<&Expression<'_>> = arguments
            .arguments
            .iter()
            .filter_map(|argument| match argument {
                Argument::Positional(argument) => Some(argument.value),
                Argument::Named(_) => None,
            })
            .collect();

        Ok(Some(match (name, taken.as_slice()) {
            (b"begin", [call]) => {
                let held = body.temporary(Type::Async);
                let begin = vec![
                    mir::Statement::Set(held, self.expression(body, call)?),
                    mir::Statement::Evaluate(mir::Expression::Begin(Box::new(mir::Expression::Local(held)))),
                ];

                mir::Expression::Around(begin, Box::new(mir::Expression::Bool(true)), Vec::new())
            }
            (b"poll", [_]) => {
                let (held, done) = (body.temporary(Type::Async), body.temporary(Type::Bool));
                let call = || Box::new(mir::Expression::Local(held));
                let thrown = mir::Statement::Evaluate(mir::Expression::Taken(call(), None));
                let before = vec![
                    mir::Statement::Set(held, self.expression(body, taken[0])?),
                    mir::Statement::Set(done, mir::Expression::Poll(call())),
                    when(mir::Expression::Local(done), vec![thrown]),
                ];

                mir::Expression::Around(before, Box::new(mir::Expression::Local(done)), Vec::new())
            }
            // `Internal.contains([held], value)`, whether two values of a type parameter's are equal. Two of a type with no
            // equality are not.
            (b"contains", [Expression::Array(held), value])
                if let [ArrayElement::Value(held)] = held.elements.as_slice() =>
            {
                let found = self.concrete(self.checked.types().expression_type(value), body.arguments);
                let Some(found) = found else {
                    return self.refuse(expression, "A comparison of values of this type");
                };
                let (left, right) = (body.temporary(found.kind()), body.temporary(found.kind()));
                let before = vec![
                    mir::Statement::Set(left, self.expression(body, held.value)?),
                    mir::Statement::Set(right, self.expression(body, value)?),
                ];
                let equal = body.tables.equal(&found, mir::Expression::Local(left), mir::Expression::Local(right));

                mir::Expression::Around(before, Box::new(equal.unwrap_or(mir::Expression::Bool(false))), Vec::new())
            }
            (b"suspend", [request]) => self.slept(body, expression, request)?,
            (b"timeout", [call, limit]) => self.limited(body, expression, call, limit)?,
            (b"parallelMap", [items, transform]) => self.on_every_core(body, expression, items, transform, false)?,
            (b"parallelFilter", [items, predicate]) => self.on_every_core(body, expression, items, predicate, true)?,
            _ => {
                return match self.request_native(body, expression, name, &taken)? {
                    Some(call) => Ok(Some(call)),
                    None => self.database_native(body, expression, name, &taken),
                };
            }
        }))
    }

    /// `List.parallel().map(transform)`, or `filter` when `keeps`. The items are run in slices, at most 256 of them,
    /// each on the core that takes it, and the slices' results are then joined in order.
    fn on_every_core(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        items: &Expression<'_>,
        function: &Expression<'_>,
        keeps: bool,
    ) -> Result<mir::Expression, Unsupported> {
        let element = self.element_of(body, items)?;
        let list = self.type_of(body, items)?;
        let kind = self.type_of(body, function)?;
        let result = self.type_of(body, expression)?;
        let (Type::List(_), Type::List(made)) = (list, result) else {
            return self.refuse(expression, "`parallel()` over these values");
        };
        let made_type = match (keeps, function_of(kind)) {
            (true, _) => element,
            (false, Some((_, Some(returns)))) => returns,
            _ => return self.refuse(expression, "`parallel().map` of a function of this type"),
        };
        let given = if keeps { Type::Bool } else { made_type };
        let parts = Type::List(result.element());

        let (all, call, size, index) = (0, 1, 2, 3);
        let (part, at, end, item) = (4, 5, 6, 7);
        let int = mir::Expression::Int;
        let arithmetic = |operator, left, right| compare(operator, left, right);
        let applied = mir::Expression::Invoke(0, Some(given), vec![read(call), read(item)]);
        let append = |value| mir::Statement::Append(mir::Place::Local(mir::Local(part)), value);
        let taken = if keeps { when(applied, vec![append(read(item))]) } else { append(applied) };
        let limit = arithmetic(mir::Binary::Add, read(at), read(size));
        let count = mir::Expression::Count(Box::new(read(all)));
        let slice = vec![
            set(part, mir::Expression::List(made, Vec::new())),
            set(at, arithmetic(mir::Binary::Multiply, read(index), read(size))),
            set(end, limit),
            when(compare(mir::Binary::Greater, read(end), count.clone()), vec![set(end, count)]),
            mir::Statement::Loop {
                condition: compare(mir::Binary::Less, read(at), read(end)),
                body: vec![set(item, mir::Expression::Index(Box::new(read(all)), Box::new(read(at)), element)), taken],
                step: vec![set(at, arithmetic(mir::Binary::Add, read(at), int(1)))],
                test_first: true,
            },
            mir::Statement::Return(Some(read(part))),
        ];
        let locals = vec![list, kind, Type::Int, Type::Int, result, Type::Int, Type::Int, element];
        let slice = body.tables.written("slice", 4, locals, result, slice);

        // At most 256 slices, so a list of few items has one for each.
        let (all, call, size, total, made_parts) = (0, 1, 2, 3, 4);
        let (from, at, one, joined) = (5, 6, 7, 8);
        let count = mir::Expression::Count(Box::new(read(all)));
        let size_of = arithmetic(mir::Binary::Divide, arithmetic(mir::Binary::Add, count.clone(), int(256)), int(256));
        let rounded = arithmetic(mir::Binary::Add, count, arithmetic(mir::Binary::Subtract, read(size), int(1)));
        let slices = arithmetic(mir::Binary::Divide, rounded, read(size));
        let run = mir::Expression::Parallel(slice, vec![read(all), read(call), read(size)], Box::new(read(total)));
        let held = mir::Expression::Count(Box::new(read(one)));
        let inner = mir::Expression::Index(Box::new(read(one)), Box::new(read(at)), made_type);
        let [start, turns] = each(at, held, vec![mir::Statement::Append(mir::Place::Local(mir::Local(joined)), inner)]);
        let [first, outer] = each(
            from,
            mir::Expression::Count(Box::new(read(made_parts))),
            vec![
                set(one, mir::Expression::Index(Box::new(read(made_parts)), Box::new(read(from)), result)),
                start,
                turns,
            ],
        );
        let whole = vec![
            set(size, size_of),
            set(total, slices),
            set(made_parts, run),
            set(joined, mir::Expression::List(made, Vec::new())),
            first,
            outer,
            mir::Statement::Return(Some(read(joined))),
        ];
        let locals = vec![list, kind, Type::Int, Type::Int, parts, Type::Int, Type::Int, result, result];
        let whole = body.tables.written("parallel", 2, locals, result, whole);
        let items = self.expression(body, items)?;
        let function = self.expression_as(body, function, Some(kind))?;

        Ok(mir::Expression::Call(whole, vec![items, function]))
    }

    /// A request to sleep, `sleep\n{milliseconds}`, to wait for a signal, `signal\n{number}\nwait`, to run a
    /// program, or to use the disk, the requests a native program makes.
    fn slept(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        request: &Expression<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let value = |part: &_| match part {
            StringPart::Expression(value) => Some(*value),
            StringPart::BracedExpression(braced) => Some(braced.expression),
            StringPart::Literal(_) => None,
        };
        let answer = Box::new(mir::Expression::Text(Vec::new()));
        let pause = |nanoseconds| {
            let until = mir::Expression::Runtime("sharp_wait_until", Type::Int, vec![nanoseconds]);

            mir::Statement::Evaluate(mir::Expression::Wait(Box::new(until)))
        };
        // `turn`, the request of a page's call that waits for the browser: it goes on with the next turn of the page.
        if let Expression::Literal(Literal::String(text)) = request.unparenthesized()
            && text.value == Some(b"turn".as_slice())
        {
            let pause = vec![mir::Statement::Evaluate(mir::Expression::Pause)];

            return Ok(mir::Expression::Around(pause, answer, Vec::new()));
        }
        if let Expression::CompositeString(CompositeString::Interpolated(string)) = request.unparenthesized() {
            match string.parts.as_slice() {
                [StringPart::Literal(kind), rest] if kind.value == Some(b"sleep\n".as_slice()) => {
                    if let Some(milliseconds) = value(rest) {
                        let milliseconds = self.expression(body, milliseconds)?;
                        let nanoseconds = compare(mir::Binary::Multiply, milliseconds, mir::Expression::Int(1_000_000));

                        return Ok(mir::Expression::Around(vec![pause(nanoseconds)], answer, Vec::new()));
                    }
                }
                [StringPart::Literal(kind), number, StringPart::Literal(end)]
                    if kind.value == Some(b"signal\n".as_slice()) && end.value == Some(b"\nwait".as_slice()) =>
                {
                    if let Some(number) = value(number) {
                        let number = self.expression(body, number)?;
                        let (signal, seen) = (body.temporary(Type::Int), body.temporary(Type::Int));
                        let count = || {
                            let signal = mir::Expression::Local(signal);

                            mir::Expression::Runtime("sharp_signal_count", Type::Int, vec![signal])
                        };
                        let waits = mir::Statement::Loop {
                            condition: compare(mir::Binary::Equal, count(), mir::Expression::Local(seen)),
                            body: vec![pause(mir::Expression::Int(10_000_000))],
                            step: Vec::new(),
                            test_first: true,
                        };
                        let before =
                            vec![mir::Statement::Set(signal, number), mir::Statement::Set(seen, count()), waits];

                        return Ok(mir::Expression::Around(before, answer, Vec::new()));
                    }
                }
                _ => {}
            }
        }

        // `files\n{operation}\n`, the request of `SystemFiles`, to which its code joins what it makes of each field with
        // `fields.map(…).join("")`. The disk answers it at once, and takes the fields as they are.
        if let Expression::Binary(joined) = request.unparenthesized()
            && let Expression::CompositeString(CompositeString::Interpolated(string)) = joined.lhs.unparenthesized()
            && let [StringPart::Literal(kind), operation, ..] = string.parts.as_slice()
            && kind.value == Some(b"files\n".as_slice())
            && let Some(operation) = value(operation)
            && let Expression::Call(Call::Method(join)) = joined.rhs.unparenthesized()
            && let Expression::Call(Call::Method(map)) = join.object.unparenthesized()
        {
            let asked = vec![self.expression(body, operation)?, self.expression(body, map.object)?];

            return Ok(mir::Expression::Runtime("sharp_files_call", Type::Text, asked));
        }

        // `process\n…`, the request of `Process.run`, whose fields its code joins to the first line.
        if let Expression::Binary(joined) = request.unparenthesized()
            && let Expression::CompositeString(CompositeString::Interpolated(string)) = joined.lhs.unparenthesized()
            && let [StringPart::Literal(kind), ..] = string.parts.as_slice()
            && kind.value.is_some_and(|kind| kind.starts_with(b"process\n"))
        {
            let request = self.expression(body, request)?;
            let run = body.temporary(Type::Int);
            let asked = |native| mir::Expression::Runtime(native, Type::Int, vec![mir::Expression::Local(run)]);
            let waits = mir::Statement::Loop {
                condition: compare(mir::Binary::Equal, asked("sharp_run_over"), mir::Expression::Int(0)),
                body: vec![pause(mir::Expression::Int(1_000_000))],
                step: Vec::new(),
                test_first: true,
            };
            let start = mir::Expression::Runtime("sharp_run_start", Type::Int, vec![request]);
            let answer = mir::Expression::Runtime("sharp_run_answer", Type::Text, vec![mir::Expression::Local(run)]);
            let before = vec![mir::Statement::Set(run, start), waits];

            return Ok(mir::Expression::Around(before, Box::new(answer), Vec::new()));
        }

        self.refuse(expression, "A wait for other than a time, a signal, a process or the disk")
    }

    /// The kind of what each `Async` of the type gives.
    fn given_by(&self, expression: &Expression<'_>, found: Option<Concrete>) -> Result<Type, Unsupported> {
        match found {
            Some(Concrete::Async(Some(gives))) => Ok(gives.kind()),
            _ => self.refuse(expression, "`Async.parallel` or `Clock.timeout` of calls that give nothing"),
        }
    }

    /// `Internal.timeout(call, nanoseconds)`: whether the call ended within the limit, and what it gave. A negative
    /// limit is a fake clock's, which this program has none of.
    fn limited(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        call: &Expression<'_>,
        limit: &Expression<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let found = self.concrete(self.checked.types().expression_type(call), body.arguments);
        let gives = self.given_by(expression, found)?;
        let values = vec![self.expression(body, call)?, self.expression(body, limit)?];
        let kinds = [Type::Bool, gives];
        let outcome = tuple_type(kinds.to_vec());
        // The locals: the call, the limit in nanoseconds, the time it ends, and what it gave.
        let until = mir::Expression::Runtime("sharp_wait_until", Type::Int, vec![read(1)]);
        let ended = |ended, value| self.tuple(body, &kinds, vec![mir::Expression::Bool(ended), value]);
        let over = mir::Expression::Runtime("sharp_wait_over", Type::Bool, vec![read(2)]);
        let unwind = |stopped| {
            let values = vec![read(4), mir::Expression::Bool(stopped)];

            mir::Statement::Evaluate(mir::Expression::Runtime("sharp_chain_unwind", Type::Bool, values))
        };
        let stops = vec![
            mir::Statement::Evaluate(mir::Expression::Cancel(Box::new(read(0)))),
            unwind(true),
            mir::Statement::Return(Some(ended(false, read(3)))),
        ];
        let turn = mir::Statement::Loop {
            condition: mir::Expression::Bool(true),
            body: vec![
                when(mir::Expression::Poll(Box::new(read(0))), vec![mir::Statement::Break(0)]),
                when(over, stops),
                mir::Statement::Evaluate(mir::Expression::Pause),
            ],
            step: Vec::new(),
            test_first: true,
        };
        let statements = vec![
            set(4, mir::Expression::Runtime("sharp_chain_mark", Type::Int, Vec::new())),
            mir::Statement::Evaluate(mir::Expression::Begin(Box::new(read(0)))),
            set(2, until),
            turn,
            unwind(false),
            set(3, mir::Expression::Taken(Box::new(read(0)), Some(gives))),
            mir::Statement::Return(Some(ended(true, read(3)))),
        ];
        let locals = vec![Type::Async, Type::Int, Type::Int, gives, Type::Int];
        let run = self.task(body, "timeout", 2, locals, outcome, statements);

        Ok(mir::Expression::Await(Box::new(mir::Expression::Call(run, values)), Some(outcome)))
    }

    /// Whether the expression names the standard library's `Async`.
    pub(super) fn names_async(&self, expression: &Expression<'_>) -> bool {
        matches!(expression, Expression::ConstantAccess(name)
            if matches!(self.checked.names().binding(&name.name), Some(Binding::Class))
                && self.checked.names().get(&name.name).eq_ignore_ascii_case(ASYNC))
    }

    /// `Async.parallel(…)` or `Async.parallelAtMost(atOnce, …)`: the `Async` that runs the calls at once, at most
    /// `atOnce` together, and gives the tuple of what the calls written one by one gave, or the `List` of what the calls
    /// of a spread `List` gave.
    pub(super) fn run_at_once(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        name: &[u8],
        arguments: &ArgumentList<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let mut taken = Vec::new();
        for argument in &arguments.arguments {
            let Argument::Positional(argument) = argument else {
                return self.refuse(expression, "A call of `Async.parallel` with a named argument");
            };
            taken.push((argument.ellipsis.is_some(), argument.value));
        }
        let at_once = match name {
            b"parallel" => mir::Expression::Int(0),
            _ if taken.first().is_some_and(|(spread, _)| !spread) => {
                let at_once = self.expression(body, taken.remove(0).1)?;
                let held = body.temporary(Type::Int);
                let checked = mir::Expression::Runtime("sharp_at_once_refusal", Type::Text, vec![read(held.0)]);
                let why = body.temporary(Type::Text);
                let refused = mir::Expression::Binary(
                    mir::Binary::NotEqual,
                    Type::Text,
                    Box::new(read(why.0)),
                    Box::new(mir::Expression::Text(Vec::new())),
                );
                let thrown = mir::Expression::Exception(mir::Exception::Argument, Box::new(read(why.0)));
                let statements = vec![
                    mir::Statement::Set(held, at_once),
                    mir::Statement::Set(why, checked),
                    when(refused, vec![mir::Statement::Throw(thrown)]),
                ];

                mir::Expression::Around(statements, Box::new(read(held.0)), Vec::new())
            }
            _ => return self.refuse(expression, "A call of `Async.parallelAtMost` with no `atOnce`"),
        };
        let mut calls = Vec::with_capacity(taken.len());
        let mut kinds = Vec::with_capacity(taken.len());
        for (spread, call) in &taken {
            let found = self.concrete(self.checked.types().expression_type(call), body.arguments);
            let found = match found {
                Some(Concrete::List(element)) if *spread && taken.len() == 1 => Some(*element),
                found if !*spread => found,
                _ => return self.refuse(expression, "A call of `Async.parallel` with calls beside a spread `List`"),
            };
            kinds.push(self.given_by(expression, found)?);
            calls.push(self.expression(body, call)?);
        }
        let drive = self.driven(body);
        let found = self.concrete(self.checked.types().expression_type(expression), body.arguments);
        let as_list = matches!(found, Some(Concrete::Async(Some(gives))) if matches!(*gives, Concrete::List(_)));
        let spread = taken.first().is_some_and(|(spread, _)| *spread);
        if as_list || spread {
            let Some(&gives) = kinds.first().filter(|first| kinds.iter().all(|kind| kind == *first)) else {
                return self.refuse(expression, "A `List` of calls that give more than one type");
            };
            let results = Type::List(gives.element());
            let calls = if spread {
                calls.remove(0)
            } else {
                mir::Expression::List(Type::Async.element(), std::mem::take(&mut calls))
            };
            // The locals: `atOnce`, the calls, the results, their number, and one call's place.
            let [list, gathered, count, index] = [1, 2, 3, 4];
            let one = Box::new(mir::Expression::Index(Box::new(read(list)), Box::new(read(index)), Type::Async));
            let taken = mir::Expression::Taken(one, Some(gives));
            let append = mir::Statement::Append(mir::Place::Local(mir::Local(gathered)), taken);
            let ran = mir::Expression::Call(drive, vec![read(0), read(list)]);
            let mut statements = vec![
                mir::Statement::Evaluate(mir::Expression::Await(Box::new(ran), Some(Type::Bool))),
                set(count, mir::Expression::Count(Box::new(read(list)))),
                set(gathered, mir::Expression::List(gives.element(), Vec::new())),
            ];
            statements.extend(each(index, read(count), vec![append]));
            statements.push(mir::Statement::Return(Some(read(gathered))));
            let locals = vec![Type::Int, Type::List(Type::Async.element()), results, Type::Int, Type::Int];
            let gather = self.task(body, "gathered", 2, locals, results, statements);

            return Ok(mir::Expression::Call(gather, vec![at_once, calls]));
        }
        // The locals: `atOnce`, then each call.
        let list = (1..=calls.len()).map(read).collect();
        let list = mir::Expression::List(Type::Async.element(), list);
        let ran = mir::Expression::Call(drive, vec![read(0), list]);
        let values = kinds
            .iter()
            .enumerate()
            .map(|(place, gives)| mir::Expression::Taken(Box::new(read(place + 1)), Some(*gives)))
            .collect();
        let outcome = tuple_type(kinds.clone());
        let statements = vec![
            mir::Statement::Evaluate(mir::Expression::Await(Box::new(ran), Some(Type::Bool))),
            mir::Statement::Return(Some(self.tuple(body, &kinds, values))),
        ];
        let locals = std::iter::once(Type::Int).chain(calls.iter().map(|_| Type::Async)).collect();
        let together = self.task(body, "together", calls.len() + 1, locals, outcome, statements);
        calls.insert(0, at_once);

        Ok(mir::Expression::Call(together, calls))
    }

    /// The `async` function that runs a `List` of calls to their ends, at most `atOnce` together when it is above 0,
    /// which start in their order. When one throws, the others stop where they stand, and it throws what that one threw.
    fn driven(&self, body: &Body<'_>) -> mir::FunctionId {
        // The locals: `atOnce`, the calls, their number, how many started, how many run, whether all are at their end,
        // one call's place, and another's.
        // Each call begins a chain of calls of its own: the first call's, the chain that runs this, and whether the call
        // ended.
        let [at_once, list, count, started, running, ended, index, other, first, before, done] =
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
        let runtime = |native, kind, values| mir::Expression::Runtime(native, kind, values);
        let in_chain = |step: mir::Statement| {
            let branch = compare(mir::Binary::Add, read(first), read(index));
            let back = runtime("sharp_chain_run", Type::Int, vec![read(before)]);

            [set(before, runtime("sharp_chain_run", Type::Int, vec![branch])), step, mir::Statement::Evaluate(back)]
        };
        let call = |place| Box::new(mir::Expression::Index(Box::new(read(list)), Box::new(read(place)), Type::Async));
        let stop = vec![mir::Statement::Evaluate(mir::Expression::Cancel(call(other)))];
        let mut failed = each(other, read(started), stop).to_vec();
        failed.push(mir::Statement::Evaluate(mir::Expression::Taken(call(index), None)));
        let full = mir::Expression::And(
            Box::new(compare(mir::Binary::Greater, read(at_once), mir::Expression::Int(0))),
            Box::new(compare(mir::Binary::GreaterOrEqual, read(running), read(at_once))),
        );
        let mut starts = vec![when(full, vec![set(ended, mir::Expression::Bool(false)), mir::Statement::Break(0)])];
        starts.extend(in_chain(mir::Statement::Evaluate(mir::Expression::Begin(call(index)))));
        starts.push(set(started, compare(mir::Binary::Add, read(started), mir::Expression::Int(1))));
        let mut turn = vec![when(compare(mir::Binary::GreaterOrEqual, read(index), read(started)), starts)];
        turn.extend(in_chain(set(done, mir::Expression::Poll(call(index)))));
        turn.push(mir::Statement::If {
            condition: read(done),
            then: vec![when(mir::Expression::Failed(call(index)), failed)],
            otherwise: vec![
                set(running, compare(mir::Binary::Add, read(running), mir::Expression::Int(1))),
                set(ended, mir::Expression::Bool(false)),
            ],
        });
        let mut round = vec![set(running, mir::Expression::Int(0)), set(ended, mir::Expression::Bool(true))];
        round.extend(each(index, read(count), turn));
        round.push(when(read(ended), vec![mir::Statement::Break(0)]));
        round.push(mir::Statement::Evaluate(mir::Expression::Pause));
        let rounds = mir::Statement::Loop {
            condition: mir::Expression::Bool(true),
            body: round,
            step: Vec::new(),
            test_first: true,
        };
        let join = runtime("sharp_chains_join", Type::Bool, vec![read(first), read(count)]);
        let statements = vec![
            set(count, mir::Expression::Count(Box::new(read(list)))),
            set(started, mir::Expression::Int(0)),
            set(first, runtime("sharp_chains_fork", Type::Int, vec![read(count)])),
            mir::Statement::Try {
                body: vec![rounds],
                catches: Vec::new(),
                finally: vec![mir::Statement::Evaluate(join)],
            },
            mir::Statement::Return(Some(mir::Expression::Bool(true))),
        ];
        let mut locals = vec![Type::Int; 11];
        locals[list] = Type::List(Type::Async.element());
        locals[ended] = Type::Bool;
        locals[done] = Type::Bool;

        self.task(body, "driven", 2, locals, Type::Bool, statements)
    }

    /// An `async` function the compiler writes.
    fn task(
        &self,
        body: &Body<'_>,
        name: &str,
        parameters: usize,
        locals: Vec<Type>,
        returns: Type,
        statements: Vec<mir::Statement>,
    ) -> mir::FunctionId {
        let number = body.tables.number_function();
        let function = mir::Function {
            name: format!("{name}${}", number.0).into_bytes(),
            parameters,
            locals,
            returns: Some(returns),
            asynchronous: true,
            yields: None,
            body: statements,
        };
        body.tables.write_function(number, function);

        number
    }
}
