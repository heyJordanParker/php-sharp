//! Runs a case's commands as written on small values, smallest first, for the first that break it: a false law most
//! often fails on one of them, and a run shows that it does. It proves nothing, and finding none proves nothing either.

#![allow(clippy::similar_names, clippy::missing_asserts_for_indexing)]

use mago_hash::HashMap;
use mago_hash::HashMapExt as _;
use mago_hash::HashSet;
use mago_hash::HashSetExt as _;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::Arc;

use super::build::places;
use super::term::Term;

/// How many terms the runs of one case compute at most, a count no clock or load changes.
const WORK: u64 = 400_000;

/// How many terms deep a run goes at most, so a recursion that goes on for long ends the run and never the thread.
const DEEP: usize = 1_500;

/// How many values of one type are tried at most.
const VALUES: usize = 24;

/// How many types deep a value is built: a class that holds a class that holds a class holds no fourth.
const DEPTH: usize = 3;

/// How many numbers the code compares with are tried beside `0`, `1` and `-1`.
const NUMBERS: usize = 6;

#[derive(Debug, Clone)]
enum Value {
    Bool(bool),
    Int(i128),
    /// A text, each byte of it one character, as the solver's commands hold it.
    Text(Arc<str>),
    List(Arc<[Value]>),
    /// A value of a datatype: its constructor and its fields.
    Made(Arc<str>, Arc<[Value]>),
    /// An array: the value of each key it has one for, and the value of every other.
    Array(Arc<[(Value, Value)]>, Arc<Value>),
}

impl Value {
    fn none() -> Value {
        Value::Made("none".into(), Arc::default())
    }

    fn some(value: Value) -> Value {
        Value::Made("some".into(), vec![value].into())
    }

    fn map(entries: Vec<(Value, Value)>) -> Value {
        let keys: Vec<Value> = entries.iter().map(|(key, _)| key.clone()).collect();
        let held: Vec<(Value, Value)> = entries.into_iter().map(|(key, value)| (key, Value::some(value))).collect();

        Value::Made(
            "Map.mk".into(),
            vec![Value::List(keys.into()), Value::Array(held.into(), Arc::new(Value::none()))].into(),
        )
    }

    fn int(&self) -> Option<i128> {
        if let Value::Int(int) = self { Some(*int) } else { None }
    }

    fn bool(&self) -> Option<bool> {
        if let Value::Bool(bool) = self { Some(*bool) } else { None }
    }

    fn text(&self) -> Option<&str> {
        if let Value::Text(text) = self { Some(text) } else { None }
    }

    fn list(&self) -> Option<&[Value]> {
        if let Value::List(items) = self { Some(items) } else { None }
    }

    /// The value the array this is holds for `key`.
    fn read(&self, key: &Value) -> Option<&Value> {
        let Value::Array(held, other) = self else {
            return None;
        };

        Some(held.iter().find(|(at, _)| at == key).map_or(other, |(_, value)| value))
    }

    /// The value as the solver prints one, which [`Shown`](super::shown::Shown) writes as PHP#.
    fn term(&self) -> Term {
        let call = |head: &str, parts: Vec<Term>| Term::list([vec![Term::atom(head)], parts].concat());
        match self {
            Value::Bool(bool) => Term::atom(if *bool { "true" } else { "false" }),
            Value::Int(int) if *int < 0 => call("-", vec![Term::atom(&int.unsigned_abs().to_string())]),
            Value::Int(int) => Term::atom(&int.to_string()),
            Value::Text(text) => Term::atom(&format!("\"{}\"", text.replace('"', "\"\""))),
            Value::List(items) if items.is_empty() => Term::atom("seq.empty"),
            Value::List(items) => {
                let mut units: Vec<Term> = items.iter().map(|item| call("seq.unit", vec![item.term()])).collect();
                if units.len() == 1 { units.remove(0) } else { call("seq.++", units) }
            }
            Value::Made(name, fields) if fields.is_empty() => Term::atom(name),
            Value::Made(name, fields) => call(name, fields.iter().map(Value::term).collect()),
            // The first key is written last, as the last write is printed first.
            Value::Array(held, other) => {
                held.iter().rev().fold(call("const", vec![other.term()]), |array, (key, value)| {
                    call("store", vec![array, key.term(), value.term()])
                })
            }
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Bool(left), Value::Bool(right)) => left == right,
            (Value::Int(left), Value::Int(right)) => left == right,
            (Value::Text(left), Value::Text(right)) => left == right,
            (Value::List(left), Value::List(right)) => left == right,
            (Value::Made(left, held), Value::Made(right, kept)) => left == right && held == kept,
            (Value::Array(held, rest), Value::Array(kept, others)) => {
                let agree = |keys: &[(Value, Value)]| keys.iter().all(|(key, _)| self.read(key) == other.read(key));

                rest == others && agree(held) && agree(kept)
            }
            _ => false,
        }
    }
}

/// A definition: its parameters' names and its body.
type Defined<'job> = (Vec<&'job str>, &'job Term);

/// A datatype's constructors, each with its fields and their sorts.
type Constructors<'job> = Vec<(&'job str, Vec<(&'job str, &'job Term)>)>;

/// What a job's commands declare, which each of its cases is run with.
pub(crate) struct Small<'job> {
    defines: HashMap<&'job str, Defined<'job>>,
    datatypes: HashMap<&'job str, Constructors<'job>>,
    /// The constructor each field is of, and its place there.
    fields: HashMap<&'job str, (&'job str, usize)>,
    constructors: HashSet<&'job str>,
    work: Cell<u64>,
    deep: Cell<usize>,
}

/// The names a run knows, the last one bound last.
type Scope<'term> = Vec<(&'term str, Value)>;

impl<'job> Small<'job> {
    pub(crate) fn new(commands: &'job [Term]) -> Small<'job> {
        let mut small = Small {
            defines: HashMap::new(),
            datatypes: HashMap::new(),
            fields: HashMap::new(),
            constructors: HashSet::new(),
            work: Cell::new(0),
            deep: Cell::new(0),
        };
        for command in commands {
            match (command.head(), command.items()) {
                (Some("define-fun" | "define-fun-rec"), Some([_, name, rows, _, body])) => {
                    if let Some(name) = name.name() {
                        small.defines.insert(name, (names(rows), body));
                    }
                }
                (Some("declare-datatype"), Some([_, name, body])) => {
                    let body = match body.items() {
                        Some([par, _, constructors]) if par.name() == Some("par") => constructors,
                        _ => body,
                    };
                    let constructors = constructors(body);
                    for (constructor, fields) in &constructors {
                        small.constructors.insert(constructor);
                        for (at, (field, _)) in fields.iter().enumerate() {
                            small.fields.insert(field, (constructor, at));
                        }
                    }
                    if let Some(name) = name.name() {
                        small.datatypes.insert(name, constructors);
                    }
                }
                _ => {}
            }
        }

        small
    }

    /// The first values of the constants of `case` that break it, each by its name as the solver would print it: the
    /// facts of the case hold of them, and its claim does not. None where no small value breaks it, where the case takes
    /// no value, and where the code it runs reads what no run can know.
    pub(crate) fn breaking(&self, case: &'job [Term]) -> Option<Vec<(String, String)>> {
        let mut numbers = BTreeSet::new();
        let mut seen = HashSet::new();
        for command in case {
            self.numbers(command, &mut seen, &mut numbers);
        }
        let ints: Vec<Value> =
            [0, 1, -1].into_iter().chain(numbers.into_iter().take(NUMBERS)).map(Value::Int).collect();

        let (mut constants, mut claims) = (Vec::new(), Vec::new());
        for command in case {
            match (command.head()?, command.items()?) {
                ("declare-const", [_, name, sort]) => {
                    let values = self.values(sort, &ints, DEPTH);
                    if values.is_empty() {
                        return None;
                    }
                    constants.push((name.name()?, values));
                }
                ("assert", [_, claim]) => claims.push(claim),
                ("define-fun" | "define-fun-rec", _) => {}
                _ => return None,
            }
        }
        if constants.is_empty() {
            return None;
        }

        self.work.set(WORK);
        let most: usize = constants.iter().map(|(_, values)| values.len() - 1).sum();
        // The sum of the places of the values grows, so the smallest values of each constant come first.
        for sum in 0..=most {
            let mut chosen = Vec::with_capacity(constants.len());
            if let Some(found) = self.broken(&constants, sum, &mut chosen, &claims) {
                return Some(found);
            }
            if self.work.get() == 0 {
                return None;
            }
        }

        None
    }

    /// The first values of `constants`, whose places add up to `sum`, that each of `claims` holds of, after the
    /// `chosen` ones of the constants before.
    fn broken(
        &self,
        constants: &[(&'job str, Vec<Value>)],
        sum: usize,
        chosen: &mut Scope<'job>,
        claims: &[&'job Term],
    ) -> Option<Vec<(String, String)>> {
        let Some((name, values)) = constants.get(chosen.len()) else {
            let holds = claims.iter().all(|claim| self.run(claim, chosen).as_ref().and_then(Value::bool) == Some(true));

            return holds
                .then(|| chosen.iter().map(|(name, value)| ((*name).to_owned(), value.term().to_string())).collect());
        };
        let rest: usize = constants[chosen.len() + 1..].iter().map(|(_, values)| values.len() - 1).sum();
        for (at, value) in values.iter().enumerate().take(sum + 1).skip(sum.saturating_sub(rest)) {
            if self.work.get() == 0 {
                return None;
            }
            chosen.push((name, value.clone()));
            let found = self.broken(constants, sum - at, chosen, claims);
            chosen.pop();
            if found.is_some() {
                return found;
            }
        }

        None
    }

    /// Each number `term` and the definitions it names hold, and the one after it, but for the ends of `int`.
    fn numbers(&self, term: &'job Term, seen: &mut HashSet<&'job str>, found: &mut BTreeSet<i128>) {
        match term {
            Term::Atom(name) => {
                let name: &'job str = name;
                if let Ok(number) = name.parse::<i128>() {
                    if (2..i128::from(i64::MAX)).contains(&number) {
                        found.extend([number, number + 1]);
                    }
                } else if let Some((_, body)) = self.defines.get(name)
                    && seen.insert(name)
                {
                    self.numbers(body, seen, found);
                }
            }
            Term::List(items) => items.iter().for_each(|item| self.numbers(item, seen, found)),
        }
    }

    /// Small values of `sort`, the smallest first, and none for a sort whose values no run can know.
    fn values(&self, sort: &Term, ints: &[Value], depth: usize) -> Vec<Value> {
        let text = |text: &str| Value::Text(text.into());
        let mut values = match (sort.head(), sort.items()) {
            (None, _) => match sort.name().unwrap_or_default() {
                "Int" => ints.to_vec(),
                "Bool" => vec![Value::Bool(false), Value::Bool(true)],
                "String" => vec![text(""), text("a"), text("b")],
                name => self.made(name, ints, depth),
            },
            (Some("Option"), Some([_, of])) => {
                let mut values: Vec<Value> = self.values(of, ints, depth).into_iter().map(Value::some).collect();
                if !values.is_empty() {
                    values.insert(1, Value::none());
                }
                values
            }
            (Some("Seq"), Some([_, of])) => {
                let items = if depth == 0 { Vec::new() } else { self.values(of, ints, depth - 1) };
                let one = items.iter().map(|item| vec![item.clone()]);
                let more =
                    (2..=3).map(|length| items.iter().cycle().take(length.min(items.len() * 2)).cloned().collect());
                std::iter::once(Vec::new())
                    .chain(one)
                    .chain(more.filter(|_| !items.is_empty()))
                    .map(|items: Vec<Value>| Value::List(items.into()))
                    .collect()
            }
            (Some("Map"), Some([_, key, of])) => {
                let (keys, items) = if depth == 0 {
                    (Vec::new(), Vec::new())
                } else {
                    (self.values(key, ints, depth - 1), self.values(of, ints, depth - 1))
                };
                let mut maps = vec![Value::map(Vec::new())];
                if let Some(first) = keys.first() {
                    maps.extend(items.iter().map(|item| Value::map(vec![(first.clone(), item.clone())])));
                    maps.extend((2..=keys.len().min(3)).filter(|_| !items.is_empty()).map(|length| {
                        Value::map(keys.iter().take(length).cloned().zip(items.iter().cycle().cloned()).collect())
                    }));
                }
                maps
            }
            _ => Vec::new(),
        };
        values.truncate(VALUES);

        values
    }

    /// Small values of the datatype `name`, each of its constructors' first ones before any's later ones.
    fn made(&self, name: &str, ints: &[Value], depth: usize) -> Vec<Value> {
        let Some(constructors) = self.datatypes.get(name) else {
            return Vec::new();
        };
        let mut built: Vec<std::vec::IntoIter<Value>> = Vec::new();
        for (constructor, fields) in constructors {
            if depth == 0 && !fields.is_empty() {
                continue;
            }
            let fields: Vec<Vec<Value>> =
                fields.iter().map(|(_, sort)| self.values(sort, ints, depth.saturating_sub(1))).collect();
            if fields.iter().any(Vec::is_empty) {
                continue;
            }
            let most: usize = fields.iter().map(|values| values.len() - 1).sum();
            let mut rows = Vec::new();
            for sum in 0..=most {
                if rows.len() >= VALUES {
                    break;
                }
                combined(&fields, sum, &mut Vec::new(), &mut rows);
            }
            let made = |row: Vec<Value>| Value::Made((*constructor).into(), row.into());
            built.push(rows.into_iter().map(made).collect::<Vec<_>>().into_iter());
        }
        let mut values = Vec::new();
        while values.len() < VALUES {
            let before = values.len();
            values.extend(built.iter_mut().filter_map(Iterator::next));
            if values.len() == before {
                break;
            }
        }

        values
    }

    /// The value of `term` in `scope`, or none where a run can't know it or takes too long.
    fn run<'term>(&self, term: &'term Term, scope: &mut Scope<'term>) -> Option<Value>
    where
        'job: 'term,
    {
        let (work, deep) = (self.work.get(), self.deep.get());
        if work == 0 || deep >= DEEP {
            return None;
        }
        self.work.set(work - 1);
        self.deep.set(deep + 1);
        let value = match term {
            Term::Atom(name) => self.name(name, scope),
            Term::List(items) => self.form(items, scope),
        };
        self.deep.set(deep);

        value
    }

    fn name(&self, name: &str, scope: &Scope<'_>) -> Option<Value> {
        if let Some((_, value)) = scope.iter().rev().find(|(bound, _)| *bound == name) {
            return Some(value.clone());
        }
        match name {
            "true" => return Some(Value::Bool(true)),
            "false" => return Some(Value::Bool(false)),
            _ => {}
        }
        if let Some(text) = name.strip_prefix('"').and_then(|name| name.strip_suffix('"')) {
            return Some(Value::Text(super::shown::unescaped(&text.replace("\"\"", "\"")).into()));
        }
        if name.bytes().all(|byte| byte.is_ascii_digit()) {
            return name.parse().ok().map(Value::Int);
        }
        if let Some((parameters, body)) = self.defines.get(name) {
            return if parameters.is_empty() { self.run(body, &mut Vec::new()) } else { None };
        }

        self.constructors.get(name).map(|name| Value::Made((*name).into(), Arc::default()))
    }

    fn form<'term>(&self, items: &'term [Term], scope: &mut Scope<'term>) -> Option<Value>
    where
        'job: 'term,
    {
        let (head, parts) = items.split_first()?;
        if let Some(head) = head.items() {
            let value = self.run(parts.first()?, scope);
            return match head {
                [under, is, constructor] if under.name() == Some("_") && is.name() == Some("is") => match value? {
                    Value::Made(made, _) => Some(Value::Bool(Some(&*made) == constructor.name())),
                    _ => None,
                },
                [r#as, constant, _] if r#as.name() == Some("as") && constant.name() == Some("const") => {
                    Some(Value::Array(Arc::default(), Arc::new(value?)))
                }
                [r#as, constructor, _] if r#as.name() == Some("as") => {
                    let fields: Option<Vec<Value>> = parts.iter().map(|part| self.run(part, scope)).collect();
                    Some(Value::Made(constructor.name()?.into(), fields?.into()))
                }
                _ => None,
            };
        }
        let head = head.name()?;
        match (head, parts) {
            ("as", [name, _]) if name.name() == Some("seq.empty") => return Some(Value::List(Arc::default())),
            ("as", [name, _]) => return Some(Value::Made(name.name()?.into(), Arc::default())),
            ("!", [inner, ..]) => return self.run(inner, scope),
            ("ite", [condition, then, otherwise]) => {
                let chosen = if self.run(condition, scope)?.bool()? { then } else { otherwise };
                return self.run(chosen, scope);
            }
            ("let", [rows, body]) => {
                let mut bound = Vec::new();
                for row in rows.items()? {
                    let [name, value] = row.items()? else {
                        return None;
                    };
                    bound.push((name.name()?, self.run(value, scope)?));
                }
                let mark = scope.len();
                scope.extend(bound);
                let value = self.run(body, scope);
                scope.truncate(mark);
                return value;
            }
            ("match", [subject, arms]) => return self.matched(subject, arms.items()?, scope),
            ("and", parts) => return self.decided(parts, false, scope),
            ("or", parts) => return self.decided(parts, true, scope),
            ("=>", [when, then]) => {
                return match self.run(when, scope).as_ref().and_then(Value::bool) {
                    Some(false) => Some(Value::Bool(true)),
                    Some(true) => self.run(then, scope),
                    None => self.run(then, scope).filter(|then| then.bool() == Some(true)),
                };
            }
            ("forall", [rows, body]) => return self.each(rows, body, scope),
            ("exists", [rows, body]) => return self.one(rows, body, scope),
            _ => {}
        }
        let values: Vec<Value> = parts.iter().map(|part| self.run(part, scope)).collect::<Option<_>>()?;
        if let Some((parameters, body)) = self.defines.get(head) {
            if parameters.len() != values.len() {
                return None;
            }
            return self.run(body, &mut parameters.iter().copied().zip(values).collect());
        }
        if let Some((constructor, at)) = self.fields.get(head) {
            return match values.first()? {
                Value::Made(made, fields) if &**made == *constructor => fields.get(*at).cloned(),
                _ => None,
            };
        }
        if let Some(constructor) = self.constructors.get(head) {
            return Some(Value::Made((*constructor).into(), values.into()));
        }

        operation(head, &values)
    }

    /// Whether one of `parts` is `wanted`, as `or` asks of true and `and` of false, each only where a run knows it.
    fn decided<'term>(&self, parts: &'term [Term], wanted: bool, scope: &mut Scope<'term>) -> Option<Value>
    where
        'job: 'term,
    {
        let mut known = true;
        for part in parts {
            match self.run(part, scope).as_ref().and_then(Value::bool) {
                Some(value) if value == wanted => return Some(Value::Bool(wanted)),
                Some(_) => {}
                None => known = false,
            }
        }

        known.then_some(Value::Bool(!wanted))
    }

    fn matched<'term>(&self, subject: &'term Term, arms: &'term [Term], scope: &mut Scope<'term>) -> Option<Value>
    where
        'job: 'term,
    {
        let subject = self.run(subject, scope)?;
        for arm in arms {
            let [pattern, body] = arm.items()? else {
                return None;
            };
            let mark = scope.len();
            match (pattern, &subject) {
                (Term::Atom(name), Value::Made(made, _)) if self.constructors.contains(&**name) => {
                    if made != name {
                        continue;
                    }
                }
                (Term::Atom(name), _) => scope.push((name, subject.clone())),
                (Term::List(parts), Value::Made(made, fields)) => {
                    let (constructor, bound) = parts.split_first()?;
                    if constructor.name() != Some(made) {
                        continue;
                    }
                    for (name, field) in bound.iter().zip(fields.iter()) {
                        scope.push((name.name()?, field.clone()));
                    }
                }
                _ => return None,
            }
            let value = self.run(body, scope);
            scope.truncate(mark);
            return value;
        }

        None
    }

    /// Whether `body` holds of every value of `rows`, where those it says anything of are the places of lists or the keys
    /// a map has.
    fn each<'term>(&self, rows: &'term Term, body: &'term Term, scope: &mut Scope<'term>) -> Option<Value>
    where
        'job: 'term,
    {
        if let Some((names, lists)) = places(rows, body) {
            let most = self.most(&lists, scope)?;

            return self.at(&names, most, false, body, scope);
        }
        let [row] = rows.items()? else {
            return None;
        };
        let key = row.items()?.first()?.name()?;
        let Value::Array(entries, _) = self.reads(key, body, scope)? else {
            return None;
        };
        let mut known = true;
        for (at, _) in entries.iter() {
            scope.push((key, at.clone()));
            let value = self.run(body, scope).as_ref().and_then(Value::bool);
            scope.pop();
            match value {
                Some(false) => return Some(Value::Bool(false)),
                Some(true) => {}
                None => known = false,
            }
        }

        known.then_some(Value::Bool(true))
    }

    /// Whether `body`, which holds only of places of lists, holds of some values of `rows`.
    fn one<'term>(&self, rows: &'term Term, body: &'term Term, scope: &mut Scope<'term>) -> Option<Value>
    where
        'job: 'term,
    {
        let (claim, guard) = body.items()?.split_last()?;
        if body.head() != Some("and") {
            return None;
        }
        let guarded = Term::list(vec![Term::atom("=>"), Term::list(guard.to_vec()), claim.clone()]);
        let most = self.most(&places(rows, &guarded)?.1, scope)?;

        self.at(&names(rows), most, true, body, scope)
    }

    /// The length of the longest of `lists`.
    fn most(&self, lists: &[Term], scope: &Scope<'_>) -> Option<usize> {
        lists.iter().try_fold(0, |most, list| Some(most.max(self.run(list, &mut scope.clone())?.list()?.len())))
    }

    /// Whether `body` is `wanted` with each of `names` at one of the first `most` places, as `exists` asks of true and
    /// `forall` of false: the answer is `wanted` where it is.
    fn at<'term>(
        &self,
        names: &[&'term str],
        most: usize,
        wanted: bool,
        body: &'term Term,
        scope: &mut Scope<'term>,
    ) -> Option<Value>
    where
        'job: 'term,
    {
        let Some((name, rest)) = names.split_first() else {
            return self.run(body, scope);
        };
        let mut known = true;
        for place in 0..most {
            scope.push((name, Value::Int(place as i128)));
            let value = self.at(rest, most, wanted, body, scope).as_ref().and_then(Value::bool);
            scope.pop();
            match value {
                Some(value) if value == wanted => return Some(Value::Bool(wanted)),
                Some(_) => {}
                None => known = false,
            }
        }

        known.then_some(Value::Bool(!wanted))
    }

    /// The array that `body`, a claim of each value a map holds as `smt::all_values` writes one, reads at `key`: a key
    /// it has no value for is one the claim holds of.
    fn reads<'term>(&self, key: &str, body: &'term Term, scope: &mut Scope<'term>) -> Option<Value>
    where
        'job: 'term,
    {
        let [implies, _, claim] = body.items()? else {
            return None;
        };
        let [bind, rows, _] = claim.items()? else {
            return None;
        };
        let [_, read] = rows.items()?.first()?.items()? else {
            return None;
        };
        let [select, array, at] = read.items()? else {
            return None;
        };
        if implies.name() != Some("=>")
            || bind.name() != Some("let")
            || select.name() != Some("select")
            || at.name() != Some(key)
        {
            return None;
        }
        let array = self.run(array, scope)?;
        let Value::Array(_, other) = &array else {
            return None;
        };

        (**other == Value::none()).then_some(array)
    }
}

/// The value of the solver's own operation `head`.
fn operation(head: &str, values: &[Value]) -> Option<Value> {
    let ints = || values.iter().map(Value::int).collect::<Option<Vec<i128>>>();
    let texts = || values.iter().map(Value::text).collect::<Option<Vec<&str>>>();
    let ordered = |holds: fn(&i128, &i128) -> bool| {
        ints().map(|ints| Value::Bool(ints.windows(2).all(|pair| holds(&pair[0], &pair[1]))))
    };
    match (head, values) {
        ("not", [value]) => Some(Value::Bool(!value.bool()?)),
        ("=", [left, right]) => Some(Value::Bool(left == right)),
        ("distinct", values) => {
            Some(Value::Bool(values.iter().enumerate().all(|(at, value)| !values[..at].contains(value))))
        }
        ("+", _) => ints()?.into_iter().try_fold(0, i128::checked_add).map(Value::Int),
        ("*", _) => ints()?.into_iter().try_fold(1, i128::checked_mul).map(Value::Int),
        ("-", [value]) => value.int()?.checked_neg().map(Value::Int),
        ("-", _) => {
            let ints = ints()?;
            let (first, rest) = ints.split_first()?;
            rest.iter().try_fold(*first, |left, right| left.checked_sub(*right)).map(Value::Int)
        }
        // The solver's division rounds so that the rest is never below 0, and by 0 it gives any value.
        ("div", [left, right]) => left.int()?.checked_div_euclid(right.int()?).map(Value::Int),
        ("mod", [left, right]) => left.int()?.checked_rem_euclid(right.int()?).map(Value::Int),
        ("<", _) => ordered(i128::lt),
        ("<=", _) => ordered(i128::le),
        (">", _) => ordered(i128::gt),
        (">=", _) => ordered(i128::ge),
        ("str.from_int", [value]) => {
            let int = value.int()?;
            Some(Value::Text(if int < 0 { "".into() } else { int.to_string().into() }))
        }
        ("str.to_int", [value]) => {
            let text = value.text()?;
            let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
            if digits { text.parse().ok().map(Value::Int) } else { Some(Value::Int(-1)) }
        }
        ("str.++", _) => Some(Value::Text(texts()?.concat().into())),
        ("str.len", [value]) => Some(Value::Int(value.text()?.chars().count() as i128)),
        // A text of ASCII has as many characters as bytes, but for a line's end of two.
        ("text.characters.of", [value]) => {
            let text = value.text()?;
            (text.is_ascii() && !text.contains('\r')).then_some(Value::Int(text.len() as i128))
        }
        ("str.contains", _) => texts().map(|texts| Value::Bool(texts[0].contains(texts[1]))),
        ("str.prefixof", _) => texts().map(|texts| Value::Bool(texts[1].starts_with(texts[0]))),
        ("str.suffixof", _) => texts().map(|texts| Value::Bool(texts[1].ends_with(texts[0]))),
        ("str.at", [text, at]) => {
            let at = usize::try_from(at.int()?).ok();
            let held = at.and_then(|at| text.text().unwrap_or_default().chars().nth(at));
            text.text().map(|_| Value::Text(held.map(String::from).unwrap_or_default().into()))
        }
        ("str.substr", [text, from, length]) => {
            let characters: Vec<char> = text.text()?.chars().collect();
            Some(Value::Text(part(&characters, from.int()?, length.int()?).iter().collect::<String>().into()))
        }
        ("seq.unit", [item]) => Some(Value::List(vec![item.clone()].into())),
        ("seq.++", lists) => {
            let lists: Vec<&[Value]> = lists.iter().map(Value::list).collect::<Option<_>>()?;
            Some(Value::List(lists.concat().into()))
        }
        ("seq.len", [list]) => Some(Value::Int(list.list()?.len() as i128)),
        // A place outside the list holds a value nothing is known of.
        ("seq.nth", [list, at]) => list.list()?.get(usize::try_from(at.int()?).ok()?).cloned(),
        ("seq.at", [list, at]) => Some(Value::List(part(list.list()?, at.int()?, 1).into())),
        ("seq.extract", [list, from, length]) => {
            Some(Value::List(part(list.list()?, from.int()?, length.int()?).into()))
        }
        ("seq.update", [list, at, unit]) => {
            let mut items = list.list()?.to_vec();
            let held = usize::try_from(at.int()?).ok().and_then(|at| items.get_mut(at));
            if let (Some(held), [item]) = (held, unit.list()?) {
                *held = item.clone();
            }
            Some(Value::List(items.into()))
        }
        ("seq.contains", [list, unit]) => match unit.list()? {
            [item] => Some(Value::Bool(list.list()?.contains(item))),
            _ => None,
        },
        ("select", [array, key]) => array.read(key).cloned(),
        ("store", [array, key, value]) => {
            let Value::Array(held, other) = array else {
                return None;
            };
            let mut held = held.to_vec();
            match held.iter_mut().find(|(at, _)| at == key) {
                Some((_, old)) => *old = value.clone(),
                None => held.push((key.clone(), value.clone())),
            }
            Some(Value::Array(held.into(), Arc::clone(other)))
        }
        ("Map.values", [map]) => {
            let held = entries(map)?;
            Some(Value::List(held.into_iter().map(|(_, value)| value).collect::<Vec<_>>().into()))
        }
        ("Map.merge", [map, more]) => {
            let mut held = entries(map)?;
            for (key, value) in entries(more)? {
                match held.iter_mut().find(|(at, _)| *at == key) {
                    Some((_, old)) => *old = value,
                    None => held.push((key, value)),
                }
            }
            Some(Value::map(held))
        }
        _ => None,
    }
}

/// Each key of `map` with its value, in the order of its keys.
fn entries(map: &Value) -> Option<Vec<(Value, Value)>> {
    let Value::Made(_, fields) = map else {
        return None;
    };
    let [keys, at] = &**fields else {
        return None;
    };
    let value = |key: &Value| match at.read(key)? {
        Value::Made(_, held) => held.first().cloned(),
        _ => None,
    };

    keys.list()?.iter().map(|key| Some((key.clone(), value(key)?))).collect()
}

/// The `length` items of `items` from the place `from` on, as many as there are, and none from a place outside them.
fn part<T>(items: &[T], from: i128, length: i128) -> Vec<T>
where
    T: Clone,
{
    let (Ok(from), Ok(length)) = (usize::try_from(from), usize::try_from(length)) else {
        return Vec::new();
    };

    items.iter().skip(from).take(length).cloned().collect()
}

/// Each row of one value of each of `fields` whose places add up to `sum`, after the `chosen` ones.
fn combined(fields: &[Vec<Value>], sum: usize, chosen: &mut Vec<Value>, rows: &mut Vec<Vec<Value>>) {
    if rows.len() >= VALUES {
        return;
    }
    let Some((values, rest)) = fields.split_first() else {
        if sum == 0 {
            rows.push(chosen.clone());
        }
        return;
    };
    for (at, value) in values.iter().enumerate().take(sum + 1) {
        chosen.push(value.clone());
        combined(rest, sum - at, chosen, rows);
        chosen.pop();
    }
}

fn names(rows: &Term) -> Vec<&str> {
    rows.items().into_iter().flatten().filter_map(|row| row.items()?.first()?.name()).collect()
}

fn constructors(body: &Term) -> Constructors<'_> {
    body.items().into_iter().flatten().filter_map(constructor).collect()
}

fn constructor(row: &Term) -> Option<(&str, Vec<(&str, &Term)>)> {
    let (name, fields) = row.items()?.split_first()?;

    Some((name.name()?, fields.iter().filter_map(field).collect()))
}

fn field(row: &Term) -> Option<(&str, &Term)> {
    match row.items()? {
        [name, sort] => Some((name.name()?, sort)),
        _ => None,
    }
}
