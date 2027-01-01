//! The solver's commands as trees, and the unfolding of each method that calls itself.

#![allow(clippy::similar_names, clippy::missing_asserts_for_indexing)]

use mago_hash::HashMap;
use mago_hash::HashMapExt as _;
use mago_hash::HashSet;
use mago_hash::HashSetExt as _;
use std::cell::RefCell;
use std::fmt;
use std::hash::Hash;
use std::hash::Hasher;
use std::sync::Arc;

/// How many calls a recursion is unfolded from each call a case names.
const DEPTH: usize = 4;

/// A tree of which each list exists once on its thread, so two equal lists are one pointer, and comparing or hashing
/// one costs nothing of its size.
#[derive(Debug, Clone)]
pub(crate) enum Term {
    Atom(Arc<str>),
    List(Arc<[Term]>),
}

thread_local! {
    static LISTS: RefCell<HashSet<Arc<[Term]>>> = RefCell::new(HashSet::new());
}

/// Forgets each list this thread made.
pub(crate) fn forget() {
    LISTS.with_borrow_mut(HashSet::clear);
}

impl PartialEq for Term {
    fn eq(&self, other: &Term) -> bool {
        match (self, other) {
            (Term::Atom(left), Term::Atom(right)) => left == right,
            (Term::List(left), Term::List(right)) => Arc::ptr_eq(left, right),
            _ => false,
        }
    }
}

impl Eq for Term {}

impl Hash for Term {
    fn hash<H>(&self, state: &mut H)
    where
        H: Hasher,
    {
        match self {
            Term::Atom(name) => name.hash(state),
            Term::List(items) => Arc::as_ptr(items).hash(state),
        }
    }
}

impl Term {
    pub(crate) fn atom(name: &str) -> Term {
        Term::Atom(name.into())
    }

    pub(crate) fn list(items: Vec<Term>) -> Term {
        LISTS.with_borrow_mut(|lists| {
            if let Some(found) = lists.get(items.as_slice()) {
                return Term::List(Arc::clone(found));
            }
            let made: Arc<[Term]> = items.into();
            lists.insert(Arc::clone(&made));

            Term::List(made)
        })
    }

    pub(crate) fn name(&self) -> Option<&str> {
        match self {
            Term::Atom(name) => Some(name),
            Term::List(_) => None,
        }
    }

    pub(crate) fn items(&self) -> Option<&[Term]> {
        match self {
            Term::Atom(_) => None,
            Term::List(items) => Some(items),
        }
    }

    /// The first word of a command.
    pub(crate) fn head(&self) -> Option<&str> {
        self.items()?.first()?.name()
    }

    /// The name a declaration or definition gives.
    pub(crate) fn declares(&self) -> Option<&str> {
        match self.head()? {
            "define-sort" | "define-fun" | "define-fun-rec" | "declare-datatype" | "declare-fun" | "declare-sort" => {
                self.items()?.get(1)?.name()
            }
            _ => None,
        }
    }

    pub(crate) fn atoms<'term>(&'term self, into: &mut HashSet<&'term str>) {
        match self {
            Term::Atom(name) => {
                into.insert(name);
            }
            Term::List(items) => items.iter().for_each(|item| item.atoms(into)),
        }
    }
}

impl fmt::Display for Term {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // A name that stood between bars keeps them; a text keeps its own quotes.
            Term::Atom(name) if !name.starts_with('"') && name.bytes().any(ends_a_word) => write!(f, "|{name}|"),
            Term::Atom(name) => f.write_str(name),
            Term::List(items) => {
                f.write_str("(")?;
                for (at, item) in items.iter().enumerate() {
                    if at > 0 {
                        f.write_str(" ")?;
                    }
                    item.fmt(f)?;
                }
                f.write_str(")")
            }
        }
    }
}

fn ends_a_word(byte: u8) -> bool {
    byte.is_ascii_whitespace() || b"()\"|;".contains(&byte)
}

/// The commands `text` writes. A name between bars is the name alone.
pub(crate) fn parse(text: &str) -> Result<Vec<Term>, String> {
    let bytes = text.as_bytes();
    let mut open: Vec<Vec<Term>> = Vec::new();
    let mut top: Vec<Term> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        match bytes[at] {
            b'(' => open.push(std::mem::take(&mut top)),
            b')' => {
                let outer = open.pop().ok_or("a `)` with no `(`")?;
                let done = std::mem::replace(&mut top, outer);
                top.push(Term::list(done));
            }
            b';' => {
                while at < bytes.len() && bytes[at] != b'\n' {
                    at += 1;
                }
            }
            b'"' => {
                at += 1;
                while at < bytes.len() {
                    if bytes[at] == b'"' {
                        if bytes.get(at + 1) != Some(&b'"') {
                            break;
                        }
                        at += 1;
                    }
                    at += 1;
                }
                top.push(Term::atom(&text[start..=at.min(bytes.len() - 1)]));
            }
            b'|' => {
                at += 1;
                while at < bytes.len() && bytes[at] != b'|' {
                    at += 1;
                }
                top.push(Term::atom(&text[start + 1..at.min(bytes.len())]));
            }
            byte if byte.is_ascii_whitespace() => {}
            _ => {
                while at + 1 < bytes.len() && !ends_a_word(bytes[at + 1]) {
                    at += 1;
                }
                top.push(Term::atom(&text[start..=at]));
            }
        }
        at += 1;
    }

    if open.is_empty() { Ok(top) } else { Err("a `(` with no `)`".to_owned()) }
}

/// Each definition by its name: its parameters' names and its body.
type Defines = HashMap<Arc<str>, (Vec<Arc<str>>, Term)>;

fn parameters(rows: &Term) -> Vec<Arc<str>> {
    rows.items()
        .into_iter()
        .flatten()
        .filter_map(|row| match row.items()?.first()? {
            Term::Atom(name) => Some(Arc::clone(name)),
            Term::List(_) => None,
        })
        .collect()
}

/// `term` with each let, match of a result and definition that does not recurse written out.
fn inline(term: &Term, scope: &HashMap<Arc<str>, Term>, defines: &Defines) -> Term {
    let items = match term {
        Term::Atom(name) => {
            if let Some(value) = scope.get(name) {
                return value.clone();
            }
            return match defines.get(name) {
                Some((params, body)) if params.is_empty() => inline(body, &HashMap::new(), defines),
                _ => term.clone(),
            };
        }
        Term::List(items) => items,
    };
    match term.head() {
        Some("let") if items.len() == 3 => {
            let mut inner = scope.clone();
            for row in items[1].items().into_iter().flatten() {
                if let Some([Term::Atom(name), value]) = row.items() {
                    inner.insert(Arc::clone(name), inline(value, scope, defines));
                }
            }
            return inline(&items[2], &inner, defines);
        }
        Some("match") if items.len() == 3 => return result_match(&items[1], &items[2], term, scope, defines),
        Some("as" | "_" | "forall" | "exists" | "!") => return term.clone(),
        _ => {}
    }
    let parts: Vec<Term> = items.iter().map(|part| inline(part, scope, defines)).collect();
    if let Some(Term::Atom(head)) = parts.first()
        && !scope.contains_key(head)
        && let Some((params, body)) = defines.get(head)
    {
        let inner = params.iter().cloned().zip(parts[1..].iter().cloned()).collect();

        return inline(body, &inner, defines);
    }

    Term::list(parts)
}

/// A match of a result, its value or the throw, as an `ite`. Any other match stays as written.
fn result_match(subject: &Term, arms: &Term, whole: &Term, scope: &HashMap<Arc<str>, Term>, defines: &Defines) -> Term {
    let Some([ok, otherwise]) = arms.items() else {
        return whole.clone();
    };
    let (Some([pattern, then]), Some([thrown, last])) = (ok.items(), otherwise.items()) else {
        return whole.clone();
    };
    let Some([constructor, Term::Atom(bound)]) = pattern.items() else {
        return whole.clone();
    };
    if thrown.name() != Some("thrown") || constructor.name() != Some("ok") {
        return whole.clone();
    }
    let subject = inline(subject, scope, defines);
    let mut inner = scope.clone();
    inner.insert(Arc::clone(bound), Term::list(vec![Term::atom("got"), subject.clone()]));
    let test = Term::list(vec![Term::atom("_"), Term::atom("is"), Term::atom("ok")]);

    Term::list(vec![
        Term::atom("ite"),
        Term::list(vec![test, subject]),
        inline(then, &inner, defines),
        inline(last, scope, defines),
    ])
}

/// Each call of a function of `recursive` that `term` makes, in the order met, inner calls first.
fn calls(term: &Term, recursive: &dyn Fn(&str) -> bool, found: &mut Vec<Term>, seen: &mut HashSet<Term>) {
    let Some(items) = term.items() else {
        return;
    };
    if !seen.insert(term.clone()) {
        return;
    }
    for item in items {
        calls(item, recursive, found, seen);
    }
    if term.head().is_some_and(recursive) {
        found.push(term.clone());
    }
}

fn mentions(term: &Term, constants: &HashSet<Arc<str>>, seen: &mut HashSet<Term>) -> bool {
    match term {
        Term::Atom(name) => constants.contains(name),
        Term::List(items) => seen.insert(term.clone()) && items.iter().any(|item| mentions(item, constants, seen)),
    }
}

/// What a join of two lists holds, which the solver does not find itself: with an item on the left, it starts with the
/// left one's first item, followed by the left one's rest joined to the right one.
fn joined(join: &Term) -> Option<Term> {
    let [_, left, right @ ..] = join.items()? else {
        return None;
    };
    // A list of items alone is known at each place.
    if join.items()?[1..].iter().all(|part| part.head() == Some("seq.unit")) {
        return None;
    }
    let call = |head: &str, arguments: Vec<Term>| Term::list([vec![Term::atom(head)], arguments].concat());
    let right = match right {
        [] => return None,
        [only] => only.clone(),
        more => call("seq.++", more.to_vec()),
    };
    let zero = || Term::atom("0");
    let rest = |list: &Term| {
        let length = call("-", vec![call("seq.len", vec![list.clone()]), Term::atom("1")]);
        call("seq.extract", vec![list.clone(), Term::atom("1"), length])
    };
    let first = |list: &Term| call("seq.nth", vec![list.clone(), zero()]);
    let empty = call("=", vec![call("seq.len", vec![left.clone()]), zero()]);
    let heads = call("=", vec![first(join), first(left)]);
    let tails = call("list.same", vec![rest(join), call("seq.++", vec![rest(left), right])]);

    Some(call("assert", vec![call("or", vec![empty, call("and", vec![heads, tails])])]))
}

/// A fact of a method that calls itself on the next place of its list, `(f list at captured)`, which a solver finds
/// only by an induction it does not do: as a `lemma` command, the fact and then the steps of its proof, each the commands
/// of one check, so a method the steps do not hold for gets no fact. A sum over a join of two lists is the sum of its
/// sums over each, a count of items is from 0 to the list's length, and a list built an item for each place is as long
/// as the list. Also returns the calls the fact names.
fn induced(call: &Term, rows: &Term, sort: &Term, body: &Term) -> Option<(Term, Vec<Term>)> {
    let call_of = |head: &str, arguments: Vec<Term>| Term::list([vec![Term::atom(head)], arguments].concat());
    let (head, items, params) = (call.head()?, call.items()?, parameters(rows));
    let [list, at, ..] = params.as_slice() else {
        return None;
    };
    let past = call_of(">=", vec![Term::Atom(Arc::clone(at)), call_of("seq.len", vec![Term::Atom(Arc::clone(list))])]);
    let zero = || Term::atom("0");
    let [_, test, then, rest] = body.items()? else {
        return None;
    };
    if body.head() != Some("ite") || *test != past || items.get(2) != Some(&zero()) {
        return None;
    }
    let walked = items.get(1)?;
    let joined = match walked.items() {
        Some([_, left, right @ ..])
            if *sort == Term::atom("Int") && *then == zero() && walked.head() == Some("seq.++") =>
        {
            match right {
                [] => None,
                [only] => Some((left.clone(), only.clone())),
                more => Some((left.clone(), call_of("seq.++", more.to_vec()))),
            }
        }
        _ => None,
    };
    // `(let ((item …)) (seq.++ (seq.unit …) (f …)))`, one item kept for each place.
    let kept = rest.head() == Some("let")
        && rest.items()?.last()?.items().is_some_and(|parts| {
            matches!(parts, [join, unit, next] if *join == Term::atom("seq.++")
                && unit.head() == Some("seq.unit")
                && next.head() == Some(head))
        });
    // `(let ((item …)) (+ (ite … 1 0) (f …)))`, a count: each place adds 0 or 1.
    let one = Term::atom("1");
    let bit = |term: &Term| *term == zero() || *term == one;
    let counted = *sort == Term::atom("Int")
        && *then == zero()
        && rest.items()?.last()?.items().is_some_and(|parts| {
            matches!(parts, [plus, added, _] if *plus == Term::atom("+")
                && added.head() == Some("ite")
                && added.items().is_some_and(|arms| arms.len() == 4 && bit(&arms[2]) && bit(&arms[3])))
        });
    if joined.is_none() && !counted && !(sort.head() == Some("Seq") && kept) {
        return None;
    }

    // The proof holds for every list and every value captured, so it names none of the call's.
    let sorts: Vec<Term> = rows.items()?.iter().filter_map(|row| row.items()?.get(1).cloned()).collect();
    let (x, y, i) = (Term::atom("walk!x"), Term::atom("walk!y"), Term::atom("walk!i"));
    let captured: Vec<Term> = (2..sorts.len()).map(|place| Term::atom(&format!("walk!c{place}"))).collect();
    let function = format!("{head}!walk");
    let constant = |name: &Term, sort: &Term| call_of("declare-const", vec![name.clone(), sort.clone()]);
    let mut declared = vec![constant(&x, &sorts[0]), constant(&y, &sorts[0]), constant(&i, &sorts[1])];
    declared.extend(captured.iter().zip(&sorts[2..]).map(|(name, sort)| constant(name, sort)));
    declared.push(call_of("declare-fun", vec![Term::atom(&function), Term::list(sorts.clone()), sort.clone()]));

    let of = |list: &Term, at: &Term| call_of(&function, [vec![list.clone(), at.clone()], captured.clone()].concat());
    let written = |list: &Term, at: &Term| {
        let mut scope: HashMap<Arc<str>, Term> = HashMap::new();
        scope.insert(Arc::from(head), Term::atom(&function));
        scope.insert(Arc::clone(&params[0]), list.clone());
        scope.insert(Arc::clone(&params[1]), at.clone());
        scope.extend(params[2..].iter().cloned().zip(captured.iter().cloned()));
        let value = inline(body, &scope, &Defines::new());

        call_of("assert", vec![call_of("=", vec![of(list, at), value])])
    };
    let holds = |claim: Term| call_of("assert", vec![claim]);
    let fails = |claim: Term| holds(call_of("not", vec![claim]));
    let same = |left: Term, right: Term| call_of("=", vec![left, right]);
    let plus = |left: &Term, right: Term| call_of("+", vec![left.clone(), right]);
    let length = |list: &Term| call_of("seq.len", vec![list.clone()]);
    let within = |list: &Term| {
        let from = call_of("<=", vec![zero(), i.clone()]);
        holds(call_of("and", vec![from, call_of("<", vec![i.clone(), length(list)])]))
    };
    let ahead = plus(&i, Term::atom("1"));
    let over = |list: &Term| call_of(head, [vec![list.clone(), zero()], items[3..].to_vec()].concat());

    let (fact, parts, steps) = if let Some((left, right)) = joined {
        let both = call_of("seq.++", vec![x.clone(), y.clone()]);
        let start = plus(&length(&x), i.clone());
        let end = plus(&length(&x), length(&y));
        let whole = |at: &Term| same(of(&both, at), plus(&of(&x, at), of(&y, &zero())));
        let parts = vec![over(&left), over(&right)];
        let steps = vec![
            // Past the left list, the join is the right one: by induction from the right list's end.
            vec![
                within(&y),
                written(&both, &start),
                written(&y, &i),
                holds(same(of(&both, &plus(&length(&x), ahead.clone())), of(&y, &ahead))),
                fails(same(of(&both, &start), of(&y, &i))),
            ],
            vec![written(&both, &end), written(&y, &length(&y)), fails(same(of(&both, &end), of(&y, &length(&y))))],
            // Within the left list: by induction from its end, where the step above gives the right list.
            vec![within(&x), written(&both, &i), written(&x, &i), holds(whole(&ahead)), fails(whole(&i))],
            vec![
                holds(same(of(&both, &length(&x)), of(&y, &zero()))),
                written(&x, &length(&x)),
                fails(whole(&length(&x))),
            ],
        ];

        (same(call.clone(), call_of("+", parts.clone())), parts, steps)
    } else if counted {
        let at_most = |value: Term, most: Term| {
            call_of("and", vec![call_of("<=", vec![zero(), value.clone()]), call_of("<=", vec![value, most])])
        };
        let rest_of = |at: &Term| at_most(of(&x, at), call_of("-", vec![length(&x), at.clone()]));
        let end = length(&x);
        let steps = vec![
            // By induction from the list's end.
            vec![written(&x, &end), fails(rest_of(&end))],
            vec![within(&x), written(&x, &i), holds(rest_of(&ahead)), fails(rest_of(&i))],
        ];

        (at_most(call.clone(), length(walked)), Vec::new(), steps)
    } else {
        let rest_of = |at: &Term| same(length(&of(&x, at)), call_of("-", vec![length(&x), at.clone()]));
        let end = length(&x);
        let steps = vec![
            // By induction from the list's end.
            vec![written(&x, &end), fails(rest_of(&end))],
            vec![within(&x), written(&x, &i), holds(rest_of(&ahead)), fails(rest_of(&i))],
        ];

        (same(length(call), length(walked)), Vec::new(), steps)
    };
    let checks = steps.into_iter().map(|step| Term::list([declared.clone(), step].concat()));
    let lemma = call_of("lemma", [vec![fact], checks.collect()].concat());

    Some((lemma, parts))
}

/// Each name a `let`, a `match` arm or a quantifier of `term` binds.
fn bound_names<'term>(term: &'term Term, seen: &mut HashSet<&'term Term>, out: &mut HashSet<&'term str>) {
    let Some(items) = term.items() else {
        return;
    };
    if !seen.insert(term) {
        return;
    }
    match (term.head(), items) {
        (Some("let" | "forall" | "exists" | "lambda"), [_, rows, _]) => {
            for row in rows.items().into_iter().flatten() {
                out.extend(row.items().and_then(|row| row.first()?.name()));
            }
        }
        (Some("match"), [_, _, arms]) => {
            for pattern in arms.items().into_iter().flatten().filter_map(|arm| arm.items()?.first()) {
                pattern.atoms(out);
            }
        }
        _ => {}
    }
    for item in items {
        bound_names(item, seen, out);
    }
}

/// Each `(select (Map.at map) key)` of `term`, a map asked for a key, as the map's keys and the key.
fn asked_keys(term: &Term, seen: &mut HashSet<Term>, out: &mut Vec<(Term, Term)>) {
    // An inlined claim shares its parts, so each is read once.
    let Some(items) = term.items() else {
        return;
    };
    if !seen.insert(term.clone()) {
        return;
    }
    if let [head, at, key] = items
        && *head == Term::atom("select")
        && let Some([under, map]) = at.items()
        && *under == Term::atom("Map.at")
    {
        out.push((Term::list(vec![Term::atom("Map.keys"), map.clone()]), key.clone()));
    }
    for item in items {
        asked_keys(item, seen, out);
    }
}

/// How a fold's last step builds its result: it keeps every place, or a part of them, of a list or of a map.
enum Step {
    Maps,
    Filters,
    FiltersMap,
}

/// The shape of `step`, the value a fold gives at a place that is in the list, where `rest` says it is the fold's own call.
fn shape_of(step: &Term, rest: &dyn Fn(&Term) -> bool) -> Option<Step> {
    let unit_then = |term: &Term| {
        term.head() == Some("seq.++")
            && term
                .items()
                .is_some_and(|parts| parts.len() == 3 && parts[1].head() == Some("seq.unit") && rest(&parts[2]))
    };
    if unit_then(step) {
        return Some(Step::Maps);
    }
    let parts = step.items().filter(|parts| step.head() == Some("ite") && parts.len() == 4)?;
    if unit_then(&parts[2]) && rest(&parts[3]) {
        return Some(Step::Filters);
    }
    if parts[2].head() == Some("Map.mk") && rest(&parts[3]) {
        return Some(Step::FiltersMap);
    }

    None
}

/// The shape of the first `(ok value)` inside `term` whose value is the last step of a fold, as a fold that can throw
/// wraps its result.
fn ok_shape(term: &Term, rest: &dyn Fn(&Term) -> bool) -> Option<Step> {
    let items = term.items()?;
    if term.head() == Some("ok")
        && items.len() == 2
        && let Some(shape) = shape_of(&items[1], rest)
    {
        return Some(shape);
    }

    items.iter().find_map(|item| ok_shape(item, rest))
}

/// The fact about the length of `call`, a call of a fold that maps a list, filters a list or filters a map: a map keeps
/// each place, so its length is what is left of the list from the place `call` starts at, and a filter's is at most that.
/// `body` is `(ite past empty (let ((item …)) step))`, and `step` says which of the three the fold is. A fold that can
/// throw gives a value inside `ok`, and the fact holds of the value where the call is one.
fn counted(call: &Term, sort: &Term, body: &Term, scope: &HashMap<Arc<str>, Term>, defines: &Defines) -> Vec<Term> {
    counting(call, sort, body, scope, defines).unwrap_or_default()
}

fn counting(
    call: &Term,
    sort: &Term,
    body: &Term,
    scope: &HashMap<Arc<str>, Term>,
    defines: &Defines,
) -> Option<Vec<Term>> {
    let head = call.head()?;
    let items = call.items()?;
    let [_, _, _, walked] = body.items()? else {
        return None;
    };
    if walked.head() != Some("let") {
        return None;
    }
    let [_, bound, chosen] = walked.items()? else {
        return None;
    };
    let thrown = sort.head() == Some("Res");
    let inner = if thrown { sort.items()?.get(1)? } else { sort };
    let mut named = HashSet::new();
    chosen.atoms(&mut named);
    if !named.contains(head) {
        return None;
    }
    let rest = |term: &Term| if thrown { term.name().is_some() } else { term.head() == Some(head) };
    let shape = if thrown { ok_shape(chosen, &rest)? } else { shape_of(chosen, &rest)? };
    let (list, at) = match (inner.head(), &shape) {
        (Some("Seq"), Step::Maps | Step::Filters) => (items.get(1)?.clone(), items.get(2)?.clone()),
        (Some("Map"), Step::FiltersMap) => (items.get(2)?.clone(), items.get(3)?.clone()),
        _ => return None,
    };
    let value = if thrown { Term::list(vec![Term::atom("got"), call.clone()]) } else { call.clone() };
    let result = if matches!(shape, Step::FiltersMap) {
        Term::list(vec![Term::atom("Map.keys"), value.clone()])
    } else {
        value.clone()
    };
    let atom = Term::atom;
    let list_of = |parts: Vec<Term>| Term::list(parts);
    let length = |term: &Term| list_of(vec![atom("seq.len"), term.clone()]);
    let left = list_of(vec![
        atom("ite"),
        list_of(vec![atom(">="), at.clone(), length(&list)]),
        atom("0"),
        list_of(vec![atom("-"), length(&list), at.clone()]),
    ]);
    let relation = if matches!(shape, Step::Maps) { "=" } else { "<=" };
    let claim = list_of(vec![atom(relation), length(&result), left.clone()]);
    let guard = |claim: Term| {
        if thrown {
            let is_ok = list_of(vec![list_of(vec![atom("_"), atom("is"), atom("ok")]), call.clone()]);
            list_of(vec![atom("=>"), is_ok, claim])
        } else {
            claim
        }
    };
    let mut facts = vec![list_of(vec![atom("assert"), guard(claim)])];

    // A fold with no throw also says which items it keeps, as its own induction does: a map has, at each place, what
    // the lambda gives of the item that many places on, and a filter that keeps every item from `at` on is the list
    // from there.
    if !thrown && matches!(inner.head(), Some("Seq")) {
        let binding = bound.items()?.first()?.items()?;
        let [Term::Atom(item), _] = binding else {
            return Some(facts);
        };
        let holder = |index: Term, test: &Term| {
            let read = list_of(vec![
                atom("let"),
                list_of(vec![list_of(vec![
                    Term::Atom(Arc::clone(item)),
                    list_of(vec![atom("seq.nth"), list.clone(), index]),
                ])]),
                test.clone(),
            ]);
            inline(&read, scope, defines)
        };
        let place = atom("walk!j");
        let inside = |upper: Term| {
            list_of(vec![
                atom("and"),
                list_of(vec![atom("<="), atom("0"), place.clone()]),
                list_of(vec![atom("<"), place.clone(), upper]),
            ])
        };
        match shape {
            Step::Maps => {
                let step = chosen.items()?.get(1)?;
                let test = step.items()?.get(1)?;
                let read = holder(list_of(vec![atom("+"), at, place.clone()]), test);
                let same = list_of(vec![atom("="), list_of(vec![atom("seq.nth"), value, place.clone()]), read]);
                let each = list_of(vec![
                    atom("forall"),
                    list_of(vec![list_of(vec![place.clone(), atom("Int")])]),
                    list_of(vec![atom("=>"), inside(left), same]),
                ]);
                facts.push(list_of(vec![atom("assert"), each]));
            }
            Step::Filters => {
                let test = chosen.items()?.get(1)?;
                let all = list_of(vec![
                    atom("forall"),
                    list_of(vec![list_of(vec![place.clone(), atom("Int")])]),
                    list_of(vec![
                        atom("=>"),
                        list_of(vec![
                            atom("and"),
                            list_of(vec![atom("<="), at.clone(), place.clone()]),
                            list_of(vec![atom("<"), place.clone(), length(&list)]),
                        ]),
                        holder(place.clone(), test),
                    ]),
                ]);
                let suffix = list_of(vec![
                    atom("seq.extract"),
                    list.clone(),
                    at.clone(),
                    list_of(vec![atom("-"), length(&list), at.clone()]),
                ]);
                let whole = list_of(vec![
                    atom("=>"),
                    list_of(vec![atom("and"), list_of(vec![atom("<="), atom("0"), at]), all]),
                    list_of(vec![atom("="), value, suffix]),
                ]);
                facts.push(list_of(vec![atom("assert"), whole]));
            }
            Step::FiltersMap => {}
        }
    }

    Some(facts)
}

/// The fact an induction over `call`, a filter of a map, gives of the key `key`, as a `lemma` command: a filter keeps a
/// key that stands from its place on where the key's value passes. `body` is
/// `(ite past empty (let ((item ...)) (ite passes (Map.mk ...) (f ...))))`, over the values, the keys and the place.
fn kept(call: &Term, rows: &Term, sort: &Term, body: &Term, key: &Term) -> Option<Term> {
    let call_of = |head: &str, arguments: Vec<Term>| Term::list([vec![Term::atom(head)], arguments].concat());
    let (head, params) = (call.head()?, parameters(rows));
    let [_, _, _, walked] = body.items()? else {
        return None;
    };
    let [_, bound, chosen] = walked.items()? else {
        return None;
    };
    let [Term::Atom(element), _] = bound.items()?.first()?.items()? else {
        return None;
    };
    let [_, passes, then, rest] = chosen.items()? else {
        return None;
    };
    let filters = walked.head() == Some("let") && chosen.head() == Some("ite") && then.head() == Some("Map.mk");
    if sort.head() != Some("Map") || !filters || rest.head() != Some(head) {
        return None;
    }

    let is = |claims: Vec<Term>| call_of("and", claims);
    let below = |low: &Term, high: Term| call_of("<", vec![low.clone(), high]);
    let length = |list: &Term| call_of("seq.len", vec![list.clone()]);
    let item = |list: &Term, place: &Term| call_of("seq.nth", vec![list.clone(), place.clone()]);
    let keeps = |kept: Term, key: &Term| {
        call_of("seq.contains", vec![call_of("Map.keys", vec![kept]), call_of("seq.unit", vec![key.clone()])])
    };
    let scope_of = |arguments: &[Term]| -> HashMap<Arc<str>, Term> {
        params.iter().cloned().zip(arguments.iter().cloned()).collect()
    };
    let passing = |place: &Term, arguments: &[Term]| {
        let mut scope = scope_of(arguments);
        scope.insert(Arc::clone(element), item(&arguments[0], place));
        inline(passes, &scope, &Defines::new())
    };

    // The proof, over a function and values of its own: from the key's place down.
    let sorts: Vec<Term> = rows.items()?.iter().filter_map(|row| row.items()?.get(1).cloned()).collect();
    let function = format!("{head}!walk");
    let own: Vec<Term> = (0..sorts.len()).map(|place| Term::atom(&format!("walk!{place}"))).collect();
    let [list, keys, at, ..] = own.as_slice() else {
        return None;
    };
    let place = Term::atom("walk!p");
    let ahead = call_of("+", vec![at.clone(), Term::atom("1")]);
    let of = |at: &Term| call_of(&function, [&own[..2], std::slice::from_ref(at), &own[3..]].concat());
    let mut scope = scope_of(&own);
    scope.insert(Arc::from(head), Term::atom(&function));
    let mut declared = vec![call_of("declare-const", vec![place.clone(), Term::atom("Int")])];
    declared
        .extend(own.iter().zip(&sorts).map(|(name, sort)| call_of("declare-const", vec![name.clone(), sort.clone()])));
    declared.push(call_of("declare-fun", vec![Term::atom(&function), Term::list(sorts), sort.clone()]));
    let held = Term::atom("walk!held");
    declared.push(call_of("declare-const", vec![held.clone(), Term::atom("Int")]));
    // That the map kept from `from` on has the key at `held`, one of its places.
    let holds = |from: &Term, held: &Term| {
        let kept = call_of("Map.keys", vec![of(from)]);
        is(vec![
            call_of("<=", vec![Term::atom("0"), held.clone()]),
            below(held, length(&kept)),
            call_of("=", vec![item(&kept, held), item(keys, &place)]),
        ])
    };
    let step = |claims: Vec<Term>, held: Term| {
        let known = is(vec![
            call_of("<=", vec![Term::atom("0"), at.clone()]),
            below(&place, length(list)),
            call_of("=", vec![length(keys), length(list)]),
            call_of("=", vec![of(at), inline(body, &scope, &Defines::new())]),
        ]);
        let missing = call_of("not", vec![held]);
        let claims = [vec![known], claims, vec![missing]].concat();
        let asserted = claims.into_iter().map(|claim| call_of("assert", vec![claim]));

        Term::list(declared.iter().cloned().chain(asserted).collect())
    };
    // Its own step puts the key first, and each step before it leaves the key where it was or moves it one on.
    let moved = call_of("+", vec![held.clone(), Term::atom("1")]);
    let steps = [
        step(vec![call_of("=", vec![at.clone(), place.clone()]), passing(&place, &own)], holds(at, &Term::atom("0"))),
        step(
            vec![below(at, place.clone()), holds(&ahead, &held)],
            call_of("or", vec![holds(at, &held), holds(at, &moved)]),
        ),
    ];

    let arguments = &call.items()?[1..];
    let [list, keys, at, ..] = arguments else {
        return None;
    };
    let known = is(vec![
        call_of("<=", vec![Term::atom("0"), at.clone()]),
        call_of("<=", vec![at.clone(), place.clone()]),
        below(&place, length(list)),
        call_of("=", vec![length(keys), length(list)]),
        call_of("=", vec![item(keys, &place), key.clone()]),
        passing(&place, arguments),
    ]);
    let places = Term::list(vec![Term::list(vec![place.clone(), Term::atom("Int")])]);
    let fact = call_of("forall", vec![places, call_of("=>", vec![known, keeps(call.clone(), key)])]);

    Some(call_of("lemma", [vec![fact], steps.to_vec()].concat()))
}

fn step(name: &str) -> Term {
    Term::atom(&format!("{name}!step"))
}

/// Unfolds each method that calls itself at each call a case names on a value it does not know, and at the calls that
/// unfolding names.
pub(crate) fn unfold(commands: Vec<Term>) -> Vec<Term> {
    let mut recursive = Defines::new();
    let mut written = HashMap::new();
    let mut defines = Defines::new();
    let mut constants: HashSet<Arc<str>> = HashSet::new();
    for command in &commands {
        match (command.head(), command.items()) {
            (Some("define-fun-rec"), Some([_, Term::Atom(name), rows, sort, body])) => {
                written.insert(Arc::clone(name), (rows.clone(), sort.clone(), body.clone()));
                recursive.insert(Arc::clone(name), (parameters(rows), body.clone()));
            }
            (Some("define-fun"), Some([_, Term::Atom(name), rows, _, body])) => {
                defines.insert(Arc::clone(name), (parameters(rows), body.clone()));
            }
            (Some("declare-const"), Some([_, Term::Atom(name), _])) => {
                constants.insert(Arc::clone(name));
            }
            _ => {}
        }
    }
    if recursive.is_empty() {
        return commands;
    }

    let is_recursive = |name: &str| recursive.contains_key(name);
    let (mut asked, mut read) = (Vec::new(), HashSet::new());
    let named: Vec<Vec<Term>> = commands
        .iter()
        .map(|command| {
            let mut found = Vec::new();
            if let Some([assert, claim]) = command.items()
                && assert.name() == Some("assert")
            {
                let claim = inline(claim, &HashMap::new(), &defines);
                calls(&claim, &is_recursive, &mut found, &mut HashSet::new());
                // A key a claim binds itself means nothing outside it.
                let mut bound = HashSet::new();
                bound_names(&claim, &mut HashSet::new(), &mut bound);
                let mut keys = Vec::new();
                asked_keys(&claim, &mut read, &mut keys);
                keys.retain(|(map, key)| {
                    let mut named = HashSet::new();
                    map.atoms(&mut named);
                    key.atoms(&mut named);
                    named.is_disjoint(&bound)
                });
                asked.append(&mut keys);
            }
            found
        })
        .collect();
    let mut open: HashSet<Arc<str>> = named
        .iter()
        .flatten()
        .filter(|call| {
            call.items()
                .is_some_and(|items| items[1..].iter().any(|arg| mentions(arg, &constants, &mut HashSet::new())))
        })
        .filter_map(|call| call.head().map(Arc::from))
        .collect();
    // Methods that call each other are declared before any is defined, and open together: one left to the solver's own
    // recursion would call a method that only the steps here define.
    let tied: HashSet<Arc<str>> = commands
        .iter()
        .filter_map(|command| match (command.head(), command.items()) {
            (Some("declare-fun-rec"), Some([_, Term::Atom(name), _, _])) => Some(Arc::clone(name)),
            _ => None,
        })
        .collect();
    let mut pending: Vec<Arc<str>> = open.iter().filter(|name| tied.contains(*name)).cloned().collect();
    while let Some(name) = pending.pop() {
        if let Some((_, body)) = recursive.get(&name) {
            let mut named = HashSet::new();
            body.atoms(&mut named);
            for called in named {
                if let Some(called) = tied.get(called)
                    && open.insert(Arc::clone(called))
                {
                    pending.push(Arc::clone(called));
                }
            }
        }
    }
    let is_open = |name: &str| open.contains(name);
    let declared = |name: &Arc<str>, rows: &Term, sort: &Term| {
        let sorts = rows.items().into_iter().flatten().filter_map(|row| row.items()?.get(1).cloned()).collect();
        Term::list(vec![Term::atom("declare-fun"), Term::Atom(Arc::clone(name)), Term::list(sorts), sort.clone()])
    };

    let mut out = Vec::new();
    for (command, found) in commands.iter().zip(&named) {
        if let (Some("declare-fun-rec"), Some([_, Term::Atom(name), rows, sort])) = (command.head(), command.items())
            && open.contains(name)
        {
            out.push(declared(name, rows, sort));
            continue;
        }
        if let (Some("define-fun-rec"), Some([_, Term::Atom(name), rows, sort, body])) =
            (command.head(), command.items())
            && open.contains(name)
        {
            if !tied.contains(name) {
                out.push(declared(name, rows, sort));
            }
            out.push(Term::list(vec![Term::atom("define-fun"), step(name), rows.clone(), sort.clone(), body.clone()]));
            continue;
        }
        let mut pending: Vec<Term> = found.iter().filter(|call| call.head().is_some_and(is_open)).cloned().collect();
        let mut done: HashSet<Term> = HashSet::new();
        for round in 0..DEPTH {
            let (mut deeper, mut seen) = (Vec::new(), HashSet::new());
            // The calls a sum over a join names are unfolded as far as the call that names them.
            let mut at = 0;
            while at < pending.len() {
                let call = &pending[at].clone();
                at += 1;
                if !done.insert(call.clone()) {
                    continue;
                }
                let (Some(items), Some(head)) = (call.items(), call.head()) else {
                    continue;
                };
                let mut unfolded = vec![step(head)];
                unfolded.extend_from_slice(&items[1..]);
                let equal = Term::list(vec![Term::atom("="), call.clone(), Term::list(unfolded)]);
                out.push(Term::list(vec![Term::atom("assert"), equal]));
                out.extend(items[1..].iter().filter(|argument| argument.head() == Some("seq.++")).filter_map(joined));
                if let Some((rows, sort, body)) = written.get(head)
                    && let Some((lemma, parts)) = induced(call, rows, sort, body)
                {
                    out.push(lemma);
                    pending.extend(parts);
                }
                if round == 0
                    && let Some((rows, sort, body)) = written.get(head)
                {
                    let scope: HashMap<Arc<str>, Term> =
                        parameters(rows).into_iter().zip(items[1..].iter().cloned()).collect();
                    out.extend(counted(call, sort, body, &scope, &defines));
                }
                if let Some((rows, sort, body)) = written.get(head) {
                    let of_call = asked.iter().filter(|(keys, _)| items.get(2) == Some(keys));
                    out.extend(of_call.filter_map(|(_, key)| kept(call, rows, sort, body, key)));
                }
                if let Some((params, body)) = recursive.get(head) {
                    let scope = params.iter().cloned().zip(items[1..].iter().cloned()).collect();
                    calls(&inline(body, &scope, &defines), &is_open, &mut deeper, &mut seen);
                }
            }
            pending = deeper;
        }
        out.push(command.clone());
    }

    out
}
