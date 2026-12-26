//! The solver's commands as trees, and the unfolding of each method that calls itself.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fmt;
use std::hash::Hash;
use std::hash::Hasher;
use std::sync::Arc;

/// How many calls a recursion is unfolded from each call a case names.
pub(crate) const DEPTH: usize = 4;
/// And in the last round, where fewer calls leave the solver less to search, as a proof over a joined list needs.
pub(crate) const LAST_DEPTH: usize = 2;

/// A tree of which each list exists once on its thread, so two equal lists are one pointer, and comparing or hashing
/// one costs nothing of its size.
#[derive(Debug, Clone)]
pub(crate) enum Term {
    Atom(Arc<str>),
    List(Arc<Vec<Term>>),
}

thread_local! {
    static LISTS: RefCell<HashMap<Vec<Term>, Arc<Vec<Term>>>> = RefCell::new(HashMap::new());
}

/// Forgets each list this thread made.
pub(crate) fn forget() {
    LISTS.with_borrow_mut(HashMap::clear);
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
    fn hash<H: Hasher>(&self, state: &mut H) {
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
            let found = lists.entry(items).or_insert_with_key(|items| Arc::new(items.clone()));

            Term::List(found.clone())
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
            Term::Atom(name) => Some(name.clone()),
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
                    inner.insert(name.clone(), inline(value, scope, defines));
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
    inner.insert(bound.clone(), Term::list(vec![Term::atom("got"), subject.clone()]));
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
    items.iter().for_each(|item| calls(item, recursive, found, seen));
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

/// What a join of two lists holds, which the solver does not find itself: with nothing on the left it is the right one,
/// and else it starts with the left one's first item, followed by the left one's rest joined to the right one.
fn joined(join: &Term) -> Option<Term> {
    let [_, left, right @ ..] = join.items()? else {
        return None;
    };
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
    let alone = call("=", vec![join.clone(), right.clone()]);
    let heads = call("=", vec![first(join), first(left)]);
    let tails = call("=", vec![rest(join), call("seq.++", vec![rest(left), right])]);

    Some(call("assert", vec![call("ite", vec![empty, alone, call("and", vec![heads, tails])])]))
}

fn step(name: &str) -> Term {
    Term::atom(&format!("{name}!step"))
}

/// Unfolds each method that calls itself at each call a case names on a value it does not know, and at the calls that
/// unfolding names.
pub(crate) fn unfold(commands: Vec<Term>, depth: usize) -> Vec<Term> {
    let mut recursive = Defines::new();
    let mut defines = Defines::new();
    let mut constants: HashSet<Arc<str>> = HashSet::new();
    for command in &commands {
        match (command.head(), command.items()) {
            (Some("define-fun-rec"), Some([_, Term::Atom(name), rows, _, body])) => {
                recursive.insert(name.clone(), (parameters(rows), body.clone()));
            }
            (Some("define-fun"), Some([_, Term::Atom(name), rows, _, body])) => {
                defines.insert(name.clone(), (parameters(rows), body.clone()));
            }
            (Some("declare-const"), Some([_, Term::Atom(name), _])) => {
                constants.insert(name.clone());
            }
            _ => {}
        }
    }
    if recursive.is_empty() {
        return commands;
    }

    let is_recursive = |name: &str| recursive.contains_key(name);
    let named: Vec<Vec<Term>> = commands
        .iter()
        .map(|command| {
            let mut found = Vec::new();
            if let Some([assert, claim]) = command.items()
                && assert.name() == Some("assert")
            {
                calls(&inline(claim, &HashMap::new(), &defines), &is_recursive, &mut found, &mut HashSet::new());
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
            (Some("declare-fun-rec"), Some([_, Term::Atom(name), _, _])) => Some(name.clone()),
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
                    && open.insert(called.clone())
                {
                    pending.push(called.clone());
                }
            }
        }
    }
    let is_open = |name: &str| open.contains(name);
    let declared = |name: &Arc<str>, rows: &Term, sort: &Term| {
        let sorts = rows.items().into_iter().flatten().filter_map(|row| row.items()?.get(1).cloned()).collect();
        Term::list(vec![Term::atom("declare-fun"), Term::Atom(name.clone()), Term::list(sorts), sort.clone()])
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
        for _ in 0..depth {
            let (mut deeper, mut seen) = (Vec::new(), HashSet::new());
            for call in &pending {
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
