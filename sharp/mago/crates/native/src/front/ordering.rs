//! What a function that orders a list says, where it is short enough to read.
//!
//! `(a, b) => b.age - a.age` orders by one number of each value. A radix sort of those numbers asks nothing of the
//! program, so it runs once for each value and not for each two.

use super::Concrete;
use super::Instance;
use super::Tables;
use super::sorting;
use super::tuple_type;
use crate::mir;
use crate::mir::Type;

/// The parameters of a lambda, after the lambda itself.
const FIRST: mir::Local = mir::Local(1);
const SECOND: mir::Local = mir::Local(2);

/// Where the function that sorts by a key holds the value whose key it works out, after its two parameters.
const VALUE: mir::Local = mir::Local(2);

/// The number that orders the values of a list.
struct Key {
    /// What it is of the value in [`VALUE`].
    of: mir::Expression,
    kind: Type,
    descending: bool,
    /// Whether the order subtracts two of them, which throws where they are too far apart.
    subtracts: bool,
}

impl Tables {
    /// The function that sorts a list of `element` as [`Self::merge_sort`]'s does, by a key where `order` compares one.
    pub(super) fn sort_with(&self, element: Type, kind: Type, order: &mir::Expression) -> mir::FunctionId {
        if let Some(keys) = self.keys_of(order) {
            return self.sort_by_keys(element, kind, keys, order);
        }
        let merge = self.merge_sort(element, kind);
        let Some(key) = self.key_of(order) else {
            return merge;
        };
        let Some(symbol) = sorting(element, key.kind) else {
            return merge;
        };
        let [list, by, keys, index] = [0, 1, 3, 4].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let int = |value| Box::new(mir::Expression::Int(value));
        let whole = Type::List(element.element());
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), int(1));
        let count = Box::new(mir::Expression::Count(read(list)));
        let sorted = mir::Expression::Given(
            symbol,
            whole,
            vec![*read(list), *read(keys), mir::Expression::Bool(key.descending)],
        );
        let sorted = mir::Statement::Return(Some(sorted));
        let itself = key.of == mir::Expression::Local(VALUE) && key.kind == element;
        let near = mir::Expression::Runtime("sharp_ints_are_near", Type::Bool, vec![*read(keys)]);
        let gathers = vec![
            mir::Statement::Set(keys, mir::Expression::List(key.kind.element(), Vec::new())),
            mir::Statement::Set(index, *int(0)),
            mir::Statement::Loop {
                condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), count),
                body: vec![
                    mir::Statement::Set(VALUE, mir::Expression::Index(read(list), read(index), element)),
                    mir::Statement::Append(mir::Place::Local(keys), key.of),
                ],
                step: vec![mir::Statement::Set(index, next)],
                test_first: true,
            },
        ];
        let mut body = if itself { vec![mir::Statement::Set(keys, *read(list))] } else { gathers };
        if key.subtracts {
            let merged = mir::Expression::Call(merge, vec![*read(list), *read(by)]);
            body.push(mir::Statement::If { condition: near, then: vec![sorted], otherwise: Vec::new() });
            body.push(mir::Statement::Return(Some(merged)));
        } else {
            body.push(sorted);
        }
        let locals = vec![whole, kind, element, Type::List(key.kind.element()), Type::Int];

        self.written("sortedWith", 2, locals, whole, body)
    }

    /// The function that sorts a list of numbers or texts by themselves, for a `sortedBy` whose function gives back what it
    /// takes.
    pub(super) fn sort_values(&self, name: &[u8], element: Type, key: &mir::Expression) -> Option<mir::FunctionId> {
        if !matches!(name, b"sortedBy" | b"sortedByDescending") || self.answer_of(key)? != mir::Expression::Local(FIRST)
        {
            return None;
        }
        let list = || mir::Expression::Local(mir::Local(0));
        let whole = Type::List(element.element());
        let descending = mir::Expression::Bool(name == b"sortedByDescending");
        let sorted = mir::Expression::Given(sorting(element, element)?, whole, vec![list(), list(), descending]);

        Some(self.written("sortedBy", 1, vec![whole], whole, vec![mir::Statement::Return(Some(sorted))]))
    }

    /// The function of a `sortedBy` whose keys are tuples of the elements, which takes the list and the function. The first
    /// `ranks` elements of each key give a number each, by which the runtime sorts the places of the values. Only keys
    /// whose numbers are the same ask `order`, if the numbers don't say everything.
    pub(super) fn sort_by_ranks(
        &self,
        element: Type,
        kind: Type,
        (elements, ranks, order): (&[Concrete], usize, Option<mir::FunctionId>),
        descending: bool,
    ) -> mir::FunctionId {
        let kinds: Vec<Type> = elements.iter().map(Concrete::kind).collect();
        let class = self.add_class(b"tuple", kinds.clone(), None);
        let held = tuple_type(kinds);
        let [list, function, keys, numbers, index, value, key] = [0, 1, 2, 3, 4, 5, 6].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let compared = order.map_or(mir::Expression::Int(0), |order| {
            let of = |place| mir::Expression::Index(read(mir::Local(0)), read(mir::Local(place)), held);
            let sides = if descending { [2, 1] } else { [1, 2] };

            mir::Expression::Call(order, sides.map(of).into())
        });
        let locals = vec![Type::List(held.element()), Type::Int, Type::Int];
        let ties = self.written("order", 3, locals, Type::Int, vec![mir::Statement::Return(Some(compared))]);

        let mut keying = vec![
            mir::Statement::Set(value, mir::Expression::Index(read(list), read(index), element)),
            mir::Statement::Set(key, mir::Expression::Invoke(0, Some(held), vec![*read(function), *read(value)])),
        ];
        for (at, element) in elements.iter().enumerate().take(ranks) {
            let held = mir::Expression::Field(read(key), class, at);
            keying.push(mir::Statement::Append(mir::Place::Local(numbers), rank_of(held, element.kind(), descending)));
        }
        if order.is_some() {
            keying.push(mir::Statement::Append(mir::Place::Local(keys), *read(key)));
        }
        let (whole, ints) = (Type::List(element.element()), Type::List(Type::Int.element()));
        let locals = vec![whole, kind, Type::List(held.element()), ints, Type::Int, element, held];
        let body = vec![
            mir::Statement::Set(keys, mir::Expression::List(held.element(), Vec::new())),
            mir::Statement::Set(numbers, mir::Expression::List(Type::Int.element(), Vec::new())),
            mir::Statement::Set(index, mir::Expression::Int(0)),
            each_index(list, index, keying),
            placed(element, *read(list), mir::Expression::Ranked(ties, ranks, read(numbers), read(keys))),
        ];

        self.written("sortedBy", 2, locals, whole, body)
    }

    /// The function of a `sortedWith` whose order compares a number of two values before anything else. It takes the list
    /// and the order, which only values with the same numbers ask.
    fn sort_by_keys(&self, element: Type, kind: Type, keys: Vec<Key>, order: &mir::Expression) -> mir::FunctionId {
        let [list, numbers, index] = [0, 3, 4].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let whole = Type::List(element.element());
        let side = |place| mir::Expression::Index(read(mir::Local(0)), read(mir::Local(place)), element);
        let asked = mir::Expression::Invoke(0, Some(Type::Int), vec![order.clone(), side(1), side(2)]);
        let locals = vec![whole, Type::Int, Type::Int];
        let ties = self.written("order", 3, locals, Type::Int, vec![mir::Statement::Return(Some(asked))]);
        let width = keys.len();
        let value = mir::Expression::Index(read(list), read(index), element);
        let mut keying = vec![mir::Statement::Set(VALUE, value)];
        keying.extend(
            keys.into_iter().map(|key| {
                mir::Statement::Append(mir::Place::Local(numbers), rank_of(key.of, key.kind, key.descending))
            }),
        );
        let body = vec![
            mir::Statement::Set(numbers, mir::Expression::List(Type::Int.element(), Vec::new())),
            mir::Statement::Set(index, mir::Expression::Int(0)),
            each_index(list, index, keying),
            placed(element, *read(list), mir::Expression::Ranked(ties, width, read(numbers), read(list))),
        ];
        let locals = vec![whole, kind, element, Type::List(Type::Int.element()), Type::Int];

        self.written("sortedWith", 2, locals, whole, body)
    }

    /// What the order compares of two values, one number after the other, where it is a lambda that keeps nothing and
    /// gives each comparison back unless it is 0.
    fn keys_of(&self, order: &mir::Expression) -> Option<Vec<Key>> {
        if !keeps_nothing(order) {
            return None;
        }
        let body = self.body_of(order)?;
        let mut keys = Vec::new();
        let mut statements = body.iter().filter(|statement| !is_mark(statement));
        while let Some(statement) = statements.next() {
            let (compared, sides) = match statement {
                mir::Statement::If { condition, then, .. } => {
                    let mut then = then.iter().filter(|statement| !is_mark(statement));
                    let Some(mir::Statement::Return(Some(compared))) = then.next() else {
                        break;
                    };
                    let mir::Expression::Binary(mir::Binary::NotEqual, _, left, right) = bare(condition) else {
                        break;
                    };

                    (compared, Some((left, right)))
                }
                mir::Statement::Set(held, compared) => {
                    let Some(mir::Statement::If { condition, then, .. }) = statements.next() else {
                        break;
                    };
                    let mut then = then.iter().filter(|statement| !is_mark(statement));
                    let gives = matches!(then.next(), Some(mir::Statement::Return(Some(given)))
                        if bare(given) == &mir::Expression::Local(*held));
                    if !gives || !is_not_zero(condition, *held) {
                        break;
                    }

                    (compared, None)
                }
                mir::Statement::Return(Some(compared)) => (compared, None),
                _ => break,
            };
            let Some(key) = self.compared_key(compared) else {
                break;
            };
            if let Some((left, right)) = sides {
                let same = |side: &mir::Expression, local| {
                    let mut side = side.clone();
                    let reads = reads_one(&side, local);
                    read_value(&mut side);

                    reads && side == key.of
                };
                if !(same(left, FIRST) && same(right, SECOND) || same(left, SECOND) && same(right, FIRST)) {
                    break;
                }
            }
            let is_text = key.kind == Type::Text;
            keys.push(key);
            if is_text || matches!(statement, mir::Statement::Return(_)) {
                break;
            }
        }

        // One comparison alone has a sort of its own.
        (body.iter().filter(|statement| !is_mark(statement)).count() > 1 && !keys.is_empty()).then_some(keys)
    }

    /// What `<=>` or the `compareTo` of a `string` compares of each of the two values.
    fn compared_key(&self, compared: &mir::Expression) -> Option<Key> {
        let (kind, left, right) = match bare(compared) {
            mir::Expression::Binary(
                mir::Binary::Compare,
                kind @ (Type::Int | Type::Float | Type::Text),
                left,
                right,
            ) => (*kind, &**left, &**right),
            mir::Expression::Call(called, sides) if self.compares_texts(*called) => match sides.as_slice() {
                [left, right, mir::Expression::Bool(false)] => (Type::Text, left, right),
                _ => return None,
            },
            _ => return None,
        };

        key_between(left.clone(), right.clone(), kind, false)
    }

    fn key_of(&self, order: &mir::Expression) -> Option<Key> {
        let answer = self.answer_of(order)?;
        let mir::Expression::Binary(operator, kind, left, right) = answer else {
            return None;
        };
        let subtracts = match (operator, kind) {
            (mir::Binary::Subtract, Type::Int) => true,
            (mir::Binary::Compare, Type::Int | Type::Float | Type::Text) => false,
            _ => return None,
        };

        key_between(*left, *right, kind, subtracts)
    }

    /// Whether the function is the `compareTo` of a `string`.
    fn compares_texts(&self, function: mir::FunctionId) -> bool {
        let class = Instance { class: b"sharp\\text\\stringmembers".to_vec(), arguments: Vec::new() };
        let compares = self.signatures.get(&(class, b"compareTo".to_vec(), Vec::new()));

        compares.is_some_and(|compares| compares.id == function)
    }

    /// What a call of the lambda that `value` makes gives, where giving it is all the lambda does.
    pub(super) fn answer_of(&self, value: &mir::Expression) -> Option<mir::Expression> {
        let mut answer = None;
        for statement in self.body_of(value)? {
            match statement {
                statement if is_mark(&statement) => {}
                mir::Statement::Return(Some(value)) if answer.is_none() => answer = Some(value),
                _ => return None,
            }
        }

        answer.map(|answer| bare(&answer).clone())
    }

    /// The body of the lambda that `value` makes.
    fn body_of(&self, value: &mir::Expression) -> Option<Vec<mir::Statement>> {
        let mut made = value;
        let class = loop {
            match made {
                mir::Expression::At(_, inner) | mir::Expression::Initialize(inner, ..) => made = inner,
                mir::Expression::Allocate(class) => break *class,
                _ => return None,
            }
        };
        let added = self.added.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let class = added.classes.get(class.0.checked_sub(self.layouts.len())?)?;
        let function = class.methods.first().copied().flatten()?;
        let function = added.functions.get(function.0.checked_sub(self.first_added_function)?)?.as_ref()?;

        Some(function.body.clone())
    }
}

/// Whether the statement only says where the ones after it stand.
fn is_mark(statement: &mir::Statement) -> bool {
    matches!(
        statement,
        mir::Statement::Line(_) | mir::Statement::Shown(_) | mir::Statement::Inline(_) | mir::Statement::Instance
    )
}

/// The expression with no place in the source around it.
pub(super) fn bare(expression: &mir::Expression) -> &mir::Expression {
    match expression {
        mir::Expression::At(_, inner) => bare(inner),
        _ => expression,
    }
}

/// Whether the expression makes a lambda that reads nothing of where it stands.
fn keeps_nothing(expression: &mir::Expression) -> bool {
    match bare(expression) {
        mir::Expression::Initialize(made, _, kept) => kept.is_empty() && keeps_nothing(made),
        mir::Expression::Allocate(_) => true,
        _ => false,
    }
}

/// Whether the condition is that the local is not 0.
fn is_not_zero(condition: &mir::Expression, local: mir::Local) -> bool {
    matches!(
        bare(condition),
        mir::Expression::Binary(mir::Binary::NotEqual, Type::Int, left, right)
            if bare(left) == &mir::Expression::Local(local) && bare(right) == &mir::Expression::Int(0)
    )
}

/// What the order compares, where that is the same of each of its two values.
fn key_between(left: mir::Expression, right: mir::Expression, kind: Type, subtracts: bool) -> Option<Key> {
    let descending = reads_one(&left, SECOND);
    let (mut one, mut other) = if descending { (right, left) } else { (left, right) };
    if !reads_one(&one, FIRST) || !reads_one(&other, SECOND) {
        return None;
    }
    for key in [&mut one, &mut other] {
        read_value(key);
    }

    (one == other).then_some(Key { of: one, kind, descending, subtracts })
}

/// A number of the value, which is lower for the one that sorts first. Two texts that start the same have one number.
fn rank_of(value: mir::Expression, kind: Type, descending: bool) -> mir::Expression {
    let rank = match kind {
        Type::Text => mir::Expression::Runtime("sharp_text_rank", Type::Int, vec![value]),
        Type::Float => mir::Expression::Runtime("sharp_float_rank", Type::Int, vec![value]),
        Type::Bool => mir::Expression::Conditional(
            Box::new(value),
            Box::new(mir::Expression::Int(1)),
            Box::new(mir::Expression::Int(0)),
        ),
        _ => value,
    };

    if descending { mir::Expression::Unary(mir::Unary::BitwiseNot, Box::new(rank)) } else { rank }
}

/// The loop that runs the statements for each index of the list, which the local `index` starts at 0 for.
fn each_index(list: mir::Local, index: mir::Local, body: Vec<mir::Statement>) -> mir::Statement {
    let read = |local| Box::new(mir::Expression::Local(local));
    let one = Box::new(mir::Expression::Int(1));

    mir::Statement::Loop {
        condition: mir::Expression::Binary(
            mir::Binary::Less,
            Type::Int,
            read(index),
            Box::new(mir::Expression::Count(read(list))),
        ),
        body,
        step: vec![mir::Statement::Set(index, mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), one))],
        test_first: true,
    }
}

/// Gives the list back with its values of the type where `places` says.
fn placed(element: Type, list: mir::Expression, places: mir::Expression) -> mir::Statement {
    let symbol = match element.element() {
        mir::Element::Word | mir::Element::Maybe | mir::Element::Small(_) => "sharp_list_placed_words",
        mir::Element::Byte => "sharp_list_placed_bytes",
        mir::Element::Counted | mir::Element::Flat(_) => "sharp_list_placed_references",
        mir::Element::Mixed => "sharp_list_placed_mixed",
    };

    mir::Statement::Return(Some(mir::Expression::Given(symbol, Type::List(element.element()), vec![list, places])))
}

/// How many of the first elements of a key have a number each that is lower for the one that sorts first. No element after
/// a text counts, because two that start the same have one number.
pub(super) fn ranks_of(elements: &[Concrete]) -> usize {
    let exact = elements
        .iter()
        .take_while(|element| matches!(element, Concrete::Value(Type::Int | Type::Float | Type::Bool)))
        .count();

    exact + usize::from(matches!(elements.get(exact), Some(Concrete::Value(Type::Text))))
}

/// Whether the expression is a field of the value in the local, of one of its fields, or the value itself.
fn reads_one(expression: &mir::Expression, local: mir::Local) -> bool {
    match expression {
        mir::Expression::Local(read) => *read == local,
        mir::Expression::Field(object, ..) | mir::Expression::At(_, object) => reads_one(object, local),
        _ => false,
    }
}

/// Has what [`reads_one`] takes read the value in [`VALUE`], and takes out where the source writes it.
fn read_value(expression: &mut mir::Expression) {
    while let mir::Expression::At(_, inner) = expression {
        *expression = std::mem::replace(inner, mir::Expression::Pause);
    }
    match expression {
        mir::Expression::Local(read) => *read = VALUE,
        mir::Expression::Field(object, ..) => read_value(object),
        _ => {}
    }
}

/// `Internal.compare` of two values, each of any type. Two of one type the code names are compared as they are.
pub(super) fn compared(values: Vec<mir::Expression>) -> mir::Expression {
    let kind = |value: &mir::Expression| match value {
        mir::Expression::Boxed(kind, _) => Some(*kind),
        _ => None,
    };
    let kinds: Vec<Option<Type>> = values.iter().map(kind).collect();
    let [Some(one), Some(other)] = kinds[..] else {
        return mir::Expression::Runtime("sharp_compare", Type::Int, values);
    };
    if one != other || !matches!(one, Type::Int | Type::Float | Type::Text) {
        return mir::Expression::Runtime("sharp_compare", Type::Int, values);
    }
    let bare = |value| if let mir::Expression::Boxed(_, value) = value { value } else { Box::new(value) };
    let mut sides = values.into_iter().map(bare);
    match (sides.next(), sides.next()) {
        (Some(left), Some(right)) if one != Type::Text => {
            mir::Expression::Binary(mir::Binary::Compare, one, left, right)
        }
        (left, right) => {
            let texts = left.into_iter().chain(right).map(|side| *side).collect();

            mir::Expression::Runtime("sharp_text_order", Type::Int, texts)
        }
    }
}
