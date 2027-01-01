//! Works only those values of a list out that a `slice` right after takes.
//!
//! `people.sortedBy((person) => person.age).map((person) => person.name).slice(0, 5)` put each person in order and made
//! a list of each name for five of them. Where working a value out changes nothing and can't throw, no code tells
//! whether the slice is taken before or after, so it goes ahead of the `map`. A sort then only puts the values first that
//! the slice ends with.

use mago_hash::HashMap;

use super::borrow::is_quiet;
use super::borrow::without_site;
use super::flattened::Unset;
use super::flattened::is_safe_where;
use super::flattened::is_set;
use super::flattened::unset;
use crate::mir::Binary;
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

const SLICE: &str = "sharp_list_slice_";

/// The functions of sharp/runtime that put objects in order, and those that give only the first of them.
const FIRST: [(&str, &str); 8] = [
    ("sharp_list_sorted_references_by_ints", "sharp_list_first_references_by_ints"),
    ("sharp_list_sorted_references_by_floats", "sharp_list_first_references_by_floats"),
    ("sharp_list_sorted_references_by_texts", "sharp_list_first_references_by_texts"),
    ("sharp_list_sorted_references_by_nullables", "sharp_list_first_references_by_nullables"),
    ("sharp_list_sorted_last_references_by_ints", "sharp_list_first_references_by_ints"),
    ("sharp_list_sorted_last_references_by_floats", "sharp_list_first_references_by_floats"),
    ("sharp_list_sorted_last_references_by_texts", "sharp_list_first_references_by_texts"),
    ("sharp_list_sorted_last_references_by_nullables", "sharp_list_first_references_by_nullables"),
];

pub(super) fn with_sliced(mut program: Program) -> Program {
    let unset = unset(&program);
    let kinds: Vec<Kind> = program.functions.iter().map(|function| kind(function, &unset)).collect();
    if !kinds.contains(&Kind::Slice) {
        return program;
    }
    let mut slices = Slices { kinds, functions: std::mem::take(&mut program.functions), made: HashMap::default() };
    for at in 0..slices.kinds.len() {
        let mut body = std::mem::take(&mut slices.functions[at].body);
        walk::statements(&mut body, &mut slices);
        slices.functions[at].body = body;
    }
    program.functions = slices.functions;

    program
}

/// What a function of the program does.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Gives the values of a list from one place to another.
    Slice,
    /// Gives a value for each of a list, in their order.
    Map,
    /// Gives the values of a list in an order.
    Sort,
    Other,
}

fn kind(function: &Function, unset: &Unset) -> Kind {
    let Some(Statement::Return(Some(given))) = function.body.last() else {
        return Kind::Other;
    };
    if function.asynchronous || function.yields.is_some() {
        return Kind::Other;
    }
    match without_site(given) {
        Expression::Runtime(symbol, _, given)
            if symbol.starts_with(SLICE)
                && function.name == b"ListMembers::slice"
                && given.first().is_some_and(|list| *without_site(list) == Expression::Local(Local(0))) =>
        {
            Kind::Slice
        }
        Expression::Runtime(symbol, ..) if function.parameters == 2 && first_of(symbol).is_some() => Kind::Sort,
        Expression::Local(made) if maps(function, *made, unset) => Kind::Map,
        _ => Kind::Other,
    }
}

fn first_of(symbol: &str) -> Option<&'static str> {
    FIRST.iter().find(|(sorted, _)| *sorted == symbol).map(|(_, first)| *first)
}

/// Whether the function gives a list of one value for each of its first parameter's, which it only works out.
fn maps(function: &Function, made: Local, unset: &Unset) -> bool {
    let statements: Vec<_> = function.body.iter().filter(|found| !matches!(found, Statement::Line(_))).collect();
    let [Statement::Set(list, room), Statement::Set(at, from), Statement::Loop { condition, body, step, .. }, _] =
        statements.as_slice()
    else {
        return false;
    };
    let is = |found: &Expression, local| *without_site(found) == Expression::Local(local);
    let makes_room = matches!(room, Expression::Runtime(symbol, ..) if symbol.starts_with("sharp_list_room_"));
    let is_whole = matches!(condition, Expression::Binary(Binary::Less, Type::Int, one, count)
        if is(one, *at) && matches!(count.as_ref(), Expression::Count(list) if is(list, Local(0))));
    let counts = matches!(step.as_slice(), [Statement::Set(held, Expression::Binary(Binary::Add, Type::Int, one, by))]
        if held == at && is(one, *at) && **by == Expression::Int(1));
    let body: Vec<_> = body.iter().filter(|found| !matches!(found, Statement::Line(_))).collect();
    let [Statement::Set(_, read), works @ .., Statement::Append(Place::Local(to), value)] = body.as_slice() else {
        return false;
    };
    let reads = matches!(read, Expression::Index(list, index, _) if is(list, Local(0)) && is(index, *at));
    let is_safe = |value| is_safe_where(value, &|value| is_set(value, unset));
    let parameters = function.parameters;
    let only_works = works.iter().all(|found| {
        matches!(found, Statement::Set(local, value)
            if ![*list, *at].contains(local) && local.0 >= parameters && is_safe(value))
    });

    *list == made
        && *to == made
        && *from == Expression::Int(0)
        && makes_room
        && is_whole
        && counts
        && reads
        && only_works
        && is_safe(value)
}

struct Slices {
    kinds: Vec<Kind>,
    functions: Vec<Function>,
    /// The functions this made: a slice of a list of other elements, and a sort that gives its first values.
    made: HashMap<(usize, Made), FunctionId>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Made {
    Of(Element),
    First(i64),
}

impl Change for Slices {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let Expression::Call(slice, given) = found else {
            return false;
        };
        let slice = *slice;
        let [list, from, to] = given.as_mut_slice() else {
            return false;
        };
        if self.kind(slice) != Kind::Slice || !is_quiet(from) || !is_quiet(to) {
            return false;
        }
        while let Expression::At(_, inner) = list {
            *list = std::mem::replace(inner, Expression::Int(0));
        }
        let Expression::Call(makes, taken) = list else {
            return false;
        };
        match (self.kind(*makes), without_site(to)) {
            (Kind::Map, _) => {
                let Type::List(element) = self.functions[makes.0].locals[0] else {
                    return false;
                };
                let slice = self.slice_of(slice, element);
                let source = std::mem::replace(&mut taken[0], Expression::Int(0));
                let ends = [from, to].map(|end| std::mem::replace(end, Expression::Int(0)));
                taken[0] = Expression::Call(slice, std::iter::once(source).chain(ends).collect());
                *found = std::mem::replace(list, Expression::Int(0));
            }
            (Kind::Sort, Expression::Some(end)) => {
                let Expression::Int(end @ 0..) = **end else {
                    return false;
                };
                *makes = self.first_of(*makes, end);
            }
            _ => {}
        }

        false
    }
}

impl Slices {
    fn kind(&self, function: FunctionId) -> Kind {
        self.kinds.get(function.0).copied().unwrap_or(Kind::Other)
    }

    fn make(&mut self, of: FunctionId, made: Made, kind: Kind, change: impl FnOnce(&mut Function)) -> FunctionId {
        if let Some(found) = self.made.get(&(of.0, made)) {
            return *found;
        }
        let mut function = self.functions[of.0].clone();
        change(&mut function);
        let id = FunctionId(self.functions.len());
        self.functions.push(function);
        self.kinds.push(kind);
        self.made.insert((of.0, made), id);

        id
    }

    /// The function that slices a list of the elements as `slice` does one of its own.
    fn slice_of(&mut self, slice: FunctionId, element: Element) -> FunctionId {
        let list = Type::List(element);
        if self.functions[slice.0].locals[0] == list {
            return slice;
        }
        let symbol = match element {
            Element::Word => "sharp_list_slice_words",
            Element::Byte => "sharp_list_slice_bytes",
            Element::Counted => "sharp_list_slice_references",
            Element::Mixed => "sharp_list_slice_mixed",
            Element::Two => "sharp_list_slice_twos",
            Element::Three => "sharp_list_slice_threes",
            Element::Four => "sharp_list_slice_fours",
        };

        self.make(slice, Made::Of(element), Kind::Slice, |function| {
            function.locals[0] = list;
            function.returns = Some(list);
            if let Some(Statement::Return(Some(value))) = function.body.last_mut() {
                walk::expression(value, &mut Named { symbol, kind: list, given: None });
            }
        })
    }

    /// The function that gives what `sort` gives up to the place `end`.
    fn first_of(&mut self, sort: FunctionId, end: i64) -> FunctionId {
        self.make(sort, Made::First(end), Kind::Other, |function| {
            if let Some(Statement::Return(Some(value))) = function.body.last_mut()
                && let Expression::Runtime(symbol, kind, _) = without_site(value)
                && let Some(symbol) = first_of(symbol)
            {
                let kind = *kind;
                walk::expression(value, &mut Named { symbol, kind, given: Some(Expression::Int(end)) });
            }
        })
    }
}

/// Names another function of sharp/runtime in the one call of one, which may take one more value.
struct Named {
    symbol: &'static str,
    kind: Type,
    given: Option<Expression>,
}

impl Change for Named {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let Expression::Runtime(symbol, kind, given) = found else {
            return false;
        };
        (*symbol, *kind) = (self.symbol, self.kind);
        given.extend(self.given.take());

        true
    }
}
