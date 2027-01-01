//! Sorts a list by what its comparison reads, each of which is read once.
//!
//! `players.sortedWith((a, b) => a.points != b.points ? b.points <=> a.points : a.name.compareTo(b.name))` runs its
//! function for two values at a time, and each run reads both of them from wherever they are. What the function compares
//! first is the same expression of either value, so it is worked out once for each, and the numbers are sorted. Only
//! values whose numbers are the same are then sorted by the function itself.

use super::borrow::Node;
use super::borrow::each;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::walk;
use crate::walk::Change;

/// What the name of the compiler's own merge sort starts with, which takes a list and a function.
const SORT: &[u8] = b"sortedWith$";

/// How many values a list has at least for its keys to be worked out first.
const MANY: i64 = 16;

/// The bytes of a text that are one key.
const BYTES: i64 = 8;

/// What sharp/runtime/src/order.rs is told of a key.
const DESCENDING: i64 = 1;
const TEXT: i64 = 2;
const DIFFERENCE: i64 = 4;

/// Two locals that no function has, which stand for the two values that are compared.
const ONE: Local = Local(usize::MAX);
const OTHER: Local = Local(usize::MAX - 1);

pub(super) fn with_ranked(mut program: Program) -> Program {
    for at in 0..program.functions.len() {
        if !program.functions[at].name.starts_with(SORT) {
            continue;
        }
        let sort = program.functions[at].clone();
        let Some(order) = comparison(&sort).and_then(|compared| Ranks { program: &program }.order_of(&compared)) else {
            continue;
        };
        let merges = FunctionId(program.functions.len());
        program.functions[at] = ranked(sort.clone(), merges, order);
        program.functions.push(sort);
    }

    program
}

/// One thing that two values are compared by, as an expression of [`ONE`].
#[derive(Clone, PartialEq)]
struct Key {
    value: Expression,
    how: i64,
}

/// What values are compared by, one after another.
struct Order {
    keys: Vec<Key>,
    /// Whether two values for which each is the same are equal.
    is_whole: bool,
}

/// What the sort compares two values with, as an expression of [`ONE`] and [`OTHER`]: its first loop looks whether each
/// value is no later than the next.
fn comparison(sort: &Function) -> Option<Expression> {
    let Some(Statement::Loop { condition: Expression::And(_, follows), .. }) = sort.body.get(2) else {
        return None;
    };
    let Expression::Binary(Binary::LessOrEqual, Type::Int, compared, _) = follows.as_ref() else {
        return None;
    };
    let mut compared = compared.as_ref().clone();
    walk::expression(&mut compared, &mut Values);

    known(&compared, &[])
}

/// Names the two values where the first loop of the sort reads them from the list.
struct Values;

impl Change for Values {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let Expression::Index(list, index, _) = found else {
            return false;
        };
        if **list != Expression::Local(Local(0)) {
            return false;
        }
        *found = Expression::Local(if matches!(**index, Expression::Local(_)) { OTHER } else { ONE });

        true
    }
}

/// Puts what each local of a function holds in its place. The ones past those stay.
struct Given<'all> {
    values: &'all [Option<Expression>],
    is_known: bool,
}

impl Change for Given<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        while let Expression::At(_, value) = found {
            *found = std::mem::replace(value, Expression::Int(0));
        }
        let Expression::Local(local) = found else {
            return false;
        };
        match self.values.get(local.0) {
            Some(Some(value)) => *found = value.clone(),
            Some(None) => self.is_known = false,
            None => {}
        }

        true
    }

    fn local(&mut self, _: &mut Local) {
        self.is_known = false;
    }
}

struct Swapped;

impl Change for Swapped {
    fn local(&mut self, local: &mut Local) {
        *local = match *local {
            ONE => OTHER,
            OTHER => ONE,
            other => other,
        };
    }
}

fn swapped(value: &Expression) -> Expression {
    let mut value = value.clone();
    walk::expression(&mut value, &mut Swapped);

    value
}

struct Ranks<'program> {
    program: &'program Program,
}

impl Ranks<'_> {
    fn order_of(&self, compared: &Expression) -> Option<Order> {
        let mut order = Order { keys: Vec::new(), is_whole: false };
        self.follow(compared, &mut order);

        (!order.keys.is_empty()).then_some(order)
    }

    /// Adds what the expression compares the two values by, up to the first thing that this doesn't know.
    fn follow(&self, compared: &Expression, order: &mut Order) {
        match compared {
            Expression::Conditional(condition, then, otherwise) => {
                let Some((key, is_same)) = self.same(condition) else {
                    return;
                };
                let (equal, other) = if is_same { (then, otherwise) } else { (otherwise, then) };
                if let Some(key) = self.decides(&key, other) {
                    order.keys.push(key);
                    self.follow(equal, order);
                }
            }
            Expression::Call(function, given) => {
                let function = &self.program.functions[function.0];
                if function.asynchronous || function.yields.is_some() {
                    return;
                }
                let mut values: Vec<_> = given.iter().cloned().map(Some).collect();
                values.resize(function.locals.len(), None);
                self.statements(&function.body, &mut values, order);
            }
            compared => {
                if let Some(key) = self.key(compared) {
                    order.keys.push(key);
                    order.is_whole = true;
                }
            }
        }
    }

    fn statements(&self, statements: &[Statement], values: &mut [Option<Expression>], order: &mut Order) {
        for (at, statement) in statements.iter().enumerate() {
            match statement {
                Statement::Line(_) => {}
                Statement::Set(local, value) => values[local.0] = known(value, values),
                Statement::Return(Some(value)) => {
                    if let Some(value) = known(value, values) {
                        self.follow(&value, order);
                    }
                    return;
                }
                Statement::If { condition, then, otherwise } => {
                    let Some((key, is_same)) = known(condition, values).and_then(|condition| self.same(&condition))
                    else {
                        return;
                    };
                    let (equal, other) = if is_same { (then, otherwise) } else { (otherwise, then) };
                    let rest = &statements[at + 1..];
                    let returned = match other.iter().find(|statement| !matches!(statement, Statement::Line(_))) {
                        Some(Statement::Return(Some(value))) => known(value, values),
                        None if matches!(rest.first(), Some(Statement::Return(_))) && !equal.is_empty() => {
                            let Some(Statement::Return(Some(value))) = rest.first() else {
                                return;
                            };

                            known(value, values)
                        }
                        _ => None,
                    };
                    let Some(key) = returned.and_then(|returned| self.decides(&key, &returned)) else {
                        return;
                    };
                    order.keys.push(key);
                    let mut next = equal.clone();
                    next.extend_from_slice(rest);
                    self.statements(&next, values, order);
                    return;
                }
                _ => return,
            }
        }
    }

    /// The key that the condition says is the same for both values, and whether it says so where it holds.
    fn same(&self, condition: &Expression) -> Option<(Key, bool)> {
        let Expression::Binary(operator @ (Binary::Equal | Binary::NotEqual), kind, one, two) = condition else {
            return None;
        };
        let is_same = *operator == Binary::Equal;
        if **two == Expression::Int(0)
            && let Some(key) = self.key(one)
        {
            return Some((key, is_same));
        }

        self.value(*kind, one, two, 0).map(|key| (key, is_same))
    }

    /// The key as the expression orders values by it, where it does.
    fn decides(&self, key: &Key, compared: &Expression) -> Option<Key> {
        self.key(compared).filter(|found| found.value == key.value)
    }

    /// What the expression, which is below zero where the first value comes first, compares both values by.
    fn key(&self, compared: &Expression) -> Option<Key> {
        match compared {
            Expression::Binary(Binary::Compare, kind, one, two) => self.value(*kind, one, two, 0),
            Expression::Binary(Binary::Subtract, Type::Int, one, two) => self.value(Type::Int, one, two, DIFFERENCE),
            _ => None,
        }
    }

    /// The key that is `one` of the first value and `two` of the second, or the other way around.
    fn value(&self, kind: Type, one: &Expression, two: &Expression, how: i64) -> Option<Key> {
        let how = match kind {
            Type::Int => how,
            Type::Text => how | TEXT,
            _ => return None,
        };
        if swapped(one) != *two || !self.is_plain(one) {
            return None;
        }
        let names = |local| {
            let mut found = false;
            each(one, &mut |node| {
                found |= matches!(node, Node::Expression(Expression::Local(named)) if *named == local)
            });

            found
        };
        match (names(ONE), names(OTHER)) {
            (true, false) => Some(Key { value: one.clone(), how }),
            (false, true) => Some(Key { value: two.clone(), how: how | DESCENDING }),
            _ => None,
        }
    }

    /// Whether working the expression out changes nothing and can't throw.
    fn is_plain(&self, value: &Expression) -> bool {
        match value {
            Expression::Local(_) | Expression::Int(_) | Expression::Text(_) => true,
            Expression::Field(object, class, field) => {
                let class = &self.program.classes[class.0];

                class.late.iter().all(|late| late.field != *field) && self.is_plain(object)
            }
            Expression::TextLength(value)
            | Expression::Count(value)
            | Expression::Size(value)
            | Expression::Unary(Unary::Not, value) => self.is_plain(value),
            _ => false,
        }
    }
}

/// The expression with what each local holds in its place, or none where that is not known.
fn known(value: &Expression, values: &[Option<Expression>]) -> Option<Expression> {
    let mut value = value.clone();
    let mut given = Given { values, is_known: true };
    walk::expression(&mut value, &mut given);

    given.is_known.then_some(value)
}

/// The sort that works the keys out first, and has `by_function` sort the values for which they are the same.
fn ranked(mut sort: Function, by_function: FunctionId, order: Order) -> Function {
    let whole = sort.locals[0];
    let Some(Statement::Loop { condition: Expression::And(_, follows), .. }) = sort.body.get(2) else {
        return sort;
    };
    let mut element = Type::Object;
    each(follows, &mut |node| {
        if let Node::Expression(Expression::Index(list, _, kind)) = node
            && **list == Expression::Local(Local(0))
        {
            element = *kind;
        }
    });
    let [list, function, count, index] = [0, 1, 3, 8].map(Local);
    let mut local = |kind| {
        sort.locals.push(kind);

        Local(sort.locals.len() - 1)
    };
    let numbers = Type::List(Type::Int.element());
    let [words, keys] = [numbers; 2].map(&mut local);
    let [stop, from, place] = [Type::Int; 3].map(&mut local);
    let [result, part] = [whole; 2].map(&mut local);
    let value = local(element);

    let read = |local| Expression::Local(local);
    let math = |operator, one, two| Expression::Binary(operator, Type::Int, Box::new(one), Box::new(two));
    let below = |one, two| math(Binary::Less, read(one), read(two));
    let more = |local, by| Statement::Set(local, math(Binary::Add, read(local), Expression::Int(by)));
    let at = |list, index, kind| Expression::Index(Box::new(read(list)), Box::new(index), kind);
    let turns = |condition, body, step| Statement::Loop { condition, body, step, test_first: true };
    let add = |list, value| Statement::Append(Place::Local(list), value);
    let room = |kind: Type, count| {
        let symbol = match kind {
            Type::List(crate::mir::Element::Counted) => "sharp_list_room_references",
            Type::List(crate::mir::Element::Byte) => "sharp_list_room_bytes",
            Type::List(crate::mir::Element::Mixed) => "sharp_list_room_mixed",
            _ => "sharp_list_room_words",
        };

        Expression::Runtime(symbol, kind, vec![count])
    };
    let merged = |list| Expression::Call(by_function, vec![read(list), read(function)]);

    sort.body.truncate(4);
    sort.body.push(Statement::If {
        condition: math(Binary::Less, read(count), Expression::Int(MANY)),
        then: vec![Statement::Return(Some(merged(list)))],
        otherwise: Vec::new(),
    });
    sort.body.push(Statement::Set(words, Expression::Runtime("sharp_order_start", numbers, vec![read(count)])));
    for key in order.keys {
        let mut of_value = key.value;
        walk::expression(&mut of_value, &mut Named(value));
        let is_text = key.how & TEXT != 0;
        if is_text {
            of_value = Expression::Runtime("sharp_text_order", Type::Int, vec![of_value, read(from)]);
        }
        let works_out = vec![
            Statement::Set(keys, room(numbers, read(count))),
            Statement::Set(index, Expression::Int(0)),
            turns(
                below(index, count),
                vec![Statement::Set(value, at(list, read(index), element)), add(keys, of_value)],
                vec![more(index, 1)],
            ),
            Statement::Set(
                words,
                Expression::Runtime(
                    "sharp_order_key",
                    numbers,
                    vec![read(words), read(keys), Expression::Int(key.how)],
                ),
            ),
            Statement::End(keys),
        ];
        if is_text {
            sort.body.push(Statement::Set(from, Expression::Int(0)));
            sort.body.push(Statement::Loop {
                condition: Expression::Runtime("sharp_order_goes_on", Type::Bool, vec![read(words)]),
                body: works_out,
                step: vec![more(from, BYTES)],
                test_first: false,
            });
        } else {
            sort.body.extend(works_out);
        }
    }
    let placed =
        Expression::Runtime("sharp_order_places", numbers, vec![read(words), Expression::Bool(order.is_whole)]);
    // The places of the values that are the same as the one before them are below zero.
    let is_same = math(Binary::Less, at(words, read(stop), Type::Int), Expression::Int(0));
    let later = math(Binary::BitwiseXor, at(words, read(place), Type::Int), Expression::Int(-1));
    let first = at(list, at(words, read(index), Type::Int), element);
    let same = vec![
        Statement::Set(part, room(whole, math(Binary::Subtract, read(stop), read(index)))),
        add(part, first.clone()),
        Statement::Set(place, math(Binary::Add, read(index), Expression::Int(1))),
        turns(below(place, stop), vec![add(part, at(list, later, element))], vec![more(place, 1)]),
        Statement::Set(part, merged(part)),
        Statement::Set(place, Expression::Int(0)),
        turns(
            math(Binary::Less, read(place), Expression::Count(Box::new(read(part)))),
            vec![add(result, at(part, read(place), element))],
            vec![more(place, 1)],
        ),
        Statement::End(part),
    ];
    sort.body.extend([
        Statement::Set(words, placed),
        Statement::Set(result, room(whole, read(count))),
        Statement::Set(index, Expression::Int(0)),
        turns(
            below(index, count),
            vec![
                Statement::Set(stop, math(Binary::Add, read(index), Expression::Int(1))),
                turns(
                    Expression::And(Box::new(below(stop, count)), Box::new(is_same)),
                    Vec::new(),
                    vec![more(stop, 1)],
                ),
                Statement::If {
                    condition: math(Binary::Equal, math(Binary::Subtract, read(stop), read(index)), Expression::Int(1)),
                    then: vec![add(result, first)],
                    otherwise: same,
                },
            ],
            vec![Statement::Set(index, read(stop))],
        ),
        Statement::Return(Some(read(result))),
    ]);

    sort
}

/// Names the value whose key is worked out.
struct Named(Local);

impl Change for Named {
    fn local(&mut self, local: &mut Local) {
        if *local == ONE {
            *local = self.0;
        }
    }
}
