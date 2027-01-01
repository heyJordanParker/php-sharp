//! A question's goal and the solver's values, written as PHP# writes them.

#![allow(clippy::similar_names, clippy::missing_asserts_for_indexing)]

use mago_hash::HashMap;
use mago_hash::HashMapExt as _;
use mago_hash::HashSet;

use super::term::Term;

/// How tightly an expression binds, loosest first.
const TERNARY: u8 = 1;
const OR: u8 = 2;
const AND: u8 = 3;
const EQUALITY: u8 = 4;
const COMPARISON: u8 = 5;
const SUM: u8 = 6;
const PRODUCT: u8 = 7;
const PREFIX: u8 = 8;
const PRIMARY: u8 = 9;

/// What a job's declarations say of each name a term can hold.
pub(crate) struct Shown {
    /// Each method that does not call itself, with its parameters and its body.
    defines: HashMap<String, (Vec<String>, Term)>,
    /// Each method that calls itself, and whether its first parameter is `this`.
    recursive: HashMap<String, bool>,
    /// Each constructor's fields.
    fields: HashMap<String, Vec<String>>,
}

impl Shown {
    pub(crate) fn new(commands: &[Term]) -> Shown {
        let mut shown = Shown { defines: HashMap::new(), recursive: HashMap::new(), fields: HashMap::new() };
        // A member an implementation gives is written as the member, never as the check around what it gives.
        let fields = commands
            .iter()
            .filter(|command| command.head() == Some("declare-datatype"))
            .filter_map(|command| command.items()?.get(2)?.items())
            .flatten()
            .filter_map(|constructor| constructor.items()?.get(1..))
            .flatten()
            .filter_map(|row| row.items()?.first()?.name());
        let given: HashSet<&str> = commands
            .iter()
            .filter_map(Term::declares)
            .chain(fields)
            .filter_map(|name| name.strip_suffix(".$given"))
            .collect();
        for command in commands {
            let Some(items) = command.items() else {
                continue;
            };
            match (command.head(), items) {
                (Some("define-fun"), [_, name, rows, _, body]) => {
                    if let Some(name) = name.name().filter(|name| !given.contains(name)) {
                        shown.defines.insert(name.to_owned(), (names(rows), body.clone()));
                    }
                }
                (Some("define-fun-rec"), [_, name, rows, _, _]) => {
                    if let Some(name) = name.name() {
                        let receives = names(rows).first().is_some_and(|first| first == "this");
                        shown.recursive.insert(name.to_owned(), receives);
                    }
                }
                (Some("declare-datatype"), [_, _, body]) => shown.datatype(body),
                _ => {}
            }
        }

        shown
    }

    fn datatype(&mut self, body: &Term) {
        let body = match body.items() {
            Some([par, _, constructors]) if par.name() == Some("par") => constructors,
            _ => body,
        };
        for constructor in body.items().into_iter().flatten() {
            let Some([name, rows @ ..]) = constructor.items() else {
                continue;
            };
            let fields = rows
                .iter()
                .filter_map(|row| row.items()?.first()?.name())
                .map(|name| name.strip_suffix(".$given").unwrap_or(name).to_owned())
                .collect();
            if let Some(name) = name.name() {
                self.fields.insert(name.to_owned(), fields);
            }
        }
    }

    /// What is still to show of a case's commands: the claim it denies, with each method replaced by the branch the
    /// case decides, or None when a part of it is one PHP# has no expression for.
    pub(crate) fn goal(&self, case: &[Term]) -> Option<String> {
        let mut known: Vec<(Term, bool)> = Vec::new();
        let mut denied = None;
        for command in case {
            let Some([head, claim]) = command.items() else {
                continue;
            };
            if head.name() != Some("assert") {
                continue;
            }
            for part in conjuncts(claim) {
                match part.items() {
                    Some([not, goal]) if not.name() == Some("not") => {
                        if let Some(earlier) = denied.replace(goal.clone()) {
                            let earlier = self.reduce(&earlier, &HashMap::new(), &known, 0);
                            known.push((earlier, false));
                        }
                    }
                    _ => {
                        let part = self.reduce(&part, &HashMap::new(), &known, 0);
                        known.push((part, true));
                    }
                }
            }
        }
        let denied = denied?;
        // A law's own statement is its claim where its `when` holds.
        let goal = match self.claim(&denied) {
            Some((scope, claim)) => self.reduce(&claim, &scope, &known, 0),
            None => self.reduce(&denied, &HashMap::new(), &known, 0),
        };
        // The claim of a machine's invariant after a move.
        let goal = match goal.items() {
            Some([implies, _, claim]) if implies.name() == Some("=>") => claim.clone(),
            _ => goal,
        };
        let open: Vec<Term> =
            conjuncts(&goal).into_iter().filter(|part| !known.iter().any(|(held, so)| *so && held == part)).collect();
        let written: Option<Vec<String>> = open.iter().map(|part| self.write(part).map(|part| part.at(AND))).collect();
        let written = written?.join(" && ");

        (!written.is_empty()).then_some(written)
    }

    /// The claim a law's statement `call` makes, with its parameters' values.
    fn claim(&self, call: &Term) -> Option<(HashMap<String, Term>, Term)> {
        let [name, arguments @ ..] = call.items()? else {
            return None;
        };
        let (parameters, body) = self.defines.get(name.name()?)?;
        let [implies, _, claim] = body.items()? else {
            return None;
        };
        let scope = parameters.iter().cloned().zip(arguments.iter().cloned()).collect();

        (implies.name() == Some("=>")).then(|| (scope, claim.clone()))
    }

    /// `term` with each name of `scope` in its place, each method replaced by its body, and each branch `known`
    /// decides taken. A result that did not throw stands as its value.
    fn reduce(&self, term: &Term, scope: &HashMap<String, Term>, known: &[(Term, bool)], depth: usize) -> Term {
        let reduce = |term: &Term| self.reduce(term, scope, known, depth);
        let Some(items) = term.items() else {
            return term.name().and_then(|name| scope.get(name)).unwrap_or(term).clone();
        };
        let Some(head) = items.first() else {
            return term.clone();
        };
        match (head.name().unwrap_or_default(), &items[1..]) {
            ("as", [name, _]) => name.clone(),
            ("ok" | "got" | "Sharp.holds" | "int.ofInt" | "int.count", [value]) => reduce(value),
            ("!", [value, ..]) => reduce(value),
            ("let", [rows, body]) => {
                let mut inner = scope.clone();
                for row in rows.items().into_iter().flatten() {
                    if let Some([name, value]) = row.items()
                        && let Some(name) = name.name()
                    {
                        inner.insert(name.to_owned(), reduce(value));
                    }
                }
                self.reduce(body, &inner, known, depth)
            }
            ("match", [subject, arms]) => {
                self.matched(&reduce(subject), arms, scope, known, depth).unwrap_or_else(|| term.clone())
            }
            ("ite", [condition, then, otherwise]) => {
                let condition = reduce(condition);
                let tests = condition.name().is_some()
                    || condition.items().is_some_and(|items| {
                        items.first().is_some_and(|head| head.items().is_some() || head.name() == Some("not"))
                    });
                match tests.then(|| decided(&condition, known)).flatten() {
                    Some(true) => reduce(then),
                    Some(false) => reduce(otherwise),
                    None => {
                        let (then, otherwise) = (reduce(then), reduce(otherwise));
                        if then.name() == Some("thrown") {
                            otherwise
                        } else if otherwise.name() == Some("thrown") {
                            then
                        } else {
                            Term::list(vec![Term::atom("ite"), condition, then, otherwise])
                        }
                    }
                }
            }
            ("int.add", [left, right]) => Term::list(vec![Term::atom("+"), reduce(left), reduce(right)]),
            ("int.sub", [left, right]) => Term::list(vec![Term::atom("-"), reduce(left), reduce(right)]),
            ("int.mul", [left, right]) => Term::list(vec![Term::atom("*"), reduce(left), reduce(right)]),
            ("int.neg", [value]) => Term::list(vec![Term::atom("-"), reduce(value)]),
            ("and", parts) => {
                let mut kept: Vec<Term> = parts.iter().map(reduce).filter(|part| part.name() != Some("true")).collect();
                match kept.len() {
                    0 => Term::atom("true"),
                    1 => kept.remove(0),
                    _ => Term::list(std::iter::once(Term::atom("and")).chain(kept).collect()),
                }
            }
            (name, arguments) => {
                let arguments: Vec<Term> = arguments.iter().map(reduce).collect();
                let kept = name.ends_with(".__construct")
                    || name.ends_with(".op_Equality")
                    || name.starts_with("Sharp.Int.")
                    || matches!(name, "int.div" | "int.mod");
                if let [value] = arguments.as_slice()
                    && let Some([built, parts @ ..]) = value.items()
                    && let Some(constructor) = built.name()
                    && constructor.starts_with("mk.")
                    && let Some(fields) = self.fields.get(constructor)
                    && let Some(part) = fields.iter().position(|field| field == name).and_then(|at| parts.get(at))
                {
                    return part.clone();
                }
                // So is a field a method reads of an object of the program's own that its constructor only holds, while
                // the claim's own reads stay as written.
                if depth > 0
                    && let [value] = arguments.as_slice()
                    && let Some(part) = self.held(name, value)
                {
                    return part;
                }
                if let Some((parameters, body)) = self.defines.get(name)
                    && !kept
                    && depth < 16
                {
                    let inner = parameters.iter().cloned().zip(arguments).collect();
                    return self.reduce(body, &inner, known, depth + 1);
                }
                Term::list(std::iter::once(head.clone()).chain(arguments).collect())
            }
        }
    }

    /// The argument the field `field` holds of `value`, when `value` is a constructor of the program's own, not the
    /// standard library's, that only holds its parameters.
    fn held(&self, field: &str, value: &Term) -> Option<Term> {
        let [built, arguments @ ..] = value.items()? else {
            return None;
        };
        let built = built.name().filter(|name| name.ends_with(".__construct") && !name.starts_with("Sharp."))?;
        let (parameters, body) = self.defines.get(built)?;
        let [ok, made] = body.items()? else {
            return None;
        };
        let [constructor, parts @ ..] = made.items()? else {
            return None;
        };
        let at = self.fields.get(constructor.name()?)?.iter().position(|held| held == field)?;
        let passed = parts.get(at)?.name()?;
        let at = parameters.iter().position(|parameter| parameter == passed)?;

        (ok.name() == Some("ok")).then(|| arguments.get(at).cloned())?
    }

    /// The arm of `arms` that `subject` takes: a result's value, or a case `known` decides.
    fn matched(
        &self,
        subject: &Term,
        arms: &Term,
        scope: &HashMap<String, Term>,
        known: &[(Term, bool)],
        depth: usize,
    ) -> Option<Term> {
        let arms = arms.items()?;
        if let Some([pattern, body]) = arms.first().and_then(Term::items)
            && let Some([ok, name]) = pattern.items()
            && ok.name() == Some("ok")
        {
            let mut inner = scope.clone();
            inner.insert(name.name()?.to_owned(), subject.clone());
            return Some(self.reduce(body, &inner, known, depth));
        }
        for arm in arms {
            let [pattern, body] = arm.items()? else {
                return None;
            };
            let (constructor, bound) = match pattern.items() {
                Some([constructor, bound @ ..]) => (constructor.name()?, bound),
                _ => (pattern.name()?, &[][..]),
            };
            if decided(&tester(constructor, subject), known) == Some(true) {
                let mut inner = scope.clone();
                for (name, field) in bound.iter().zip(self.fields.get(constructor)?) {
                    let read = Term::list(vec![Term::atom(field), subject.clone()]);
                    inner.insert(name.name()?.to_owned(), read);
                }
                return Some(self.reduce(body, &inner, known, depth));
            }
        }

        None
    }

    fn write(&self, term: &Term) -> Option<Written> {
        if let Some(class) = term.name().and_then(|name| self.type_of(name)) {
            return Some(Written::new(class, PRIMARY));
        }
        let Some(items) = term.items() else {
            return self.atom(term.name()?);
        };
        let head = items.first()?;
        let arguments = &items[1..];
        if let Some([under, is, constructor]) = head.items()
            && under.name() == Some("_")
            && is.name() == Some("is")
        {
            let value = self.write(arguments.first()?)?.at(PRIMARY);
            return Some(Written::new(format!("{value} is {}", case_name(constructor.name()?)), COMPARISON));
        }
        let name = head.name()?;
        if name.starts_with("List<") && arguments.len() == 2 {
            return self.listed(&arguments[0], &arguments[1]);
        }
        if name.trim_matches('|').starts_with("Map.mk") && arguments.len() == 2 {
            return self.mapped(&arguments[1]);
        }
        let infix = |operator: &str, binds: u8| -> Option<Written> {
            let parts: Option<Vec<String>> = arguments
                .iter()
                .enumerate()
                .map(|(at, part)| Some(self.write(part)?.at(binds + u8::from(at > 0))))
                .collect();
            Some(Written::new(parts?.join(&format!(" {operator} ")), binds))
        };
        match (name, arguments) {
            ("=", [left, right]) if right.name() == Some("true") => self.write(left),
            ("=", _) => infix("==", EQUALITY),
            ("distinct", _) => infix("!=", EQUALITY),
            ("<" | "<=" | ">" | ">=", _) => infix(name, COMPARISON),
            ("+" | "str.++", _) => infix("+", SUM),
            ("-", [value]) => Some(Written::new(format!("-{}", self.write(value)?.at(PREFIX)), PREFIX)),
            ("-", _) => infix("-", SUM),
            ("*", _) => infix("*", PRODUCT),
            ("int.div", _) => infix("/", PRODUCT),
            ("int.mod", _) => infix("%", PRODUCT),
            ("and", _) => infix("&&", AND),
            ("or", _) => infix("||", OR),
            ("not", [value]) => match value.items() {
                Some([equal, left, right]) if equal.name() == Some("=") => {
                    let (left, right) = (self.write(left)?.at(EQUALITY), self.write(right)?.at(EQUALITY));
                    Some(Written::new(format!("{left} != {right}"), EQUALITY))
                }
                _ => Some(Written::new(format!("!{}", self.write(value)?.at(PREFIX)), PREFIX)),
            },
            ("ite", [condition, then, otherwise]) => {
                let condition = self.write(condition)?.at(OR);
                let (then, otherwise) = (self.write(then)?.at(OR), self.write(otherwise)?.at(TERNARY));
                Some(Written::new(format!("{condition} ? {then} : {otherwise}"), TERNARY))
            }
            ("max" | "min", _) => Some(Written::new(format!("Math.{name}({})", self.list(arguments)?), PRIMARY)),
            ("seq.len", [list]) => Some(Written::new(format!("{}.count()", self.write(list)?.at(PRIMARY)), PRIMARY)),
            ("seq.nth", [list, place]) => {
                let (list, place) = (self.write(list)?.at(PRIMARY), self.write(place)?.at(TERNARY));
                Some(Written::new(format!("{list}[{place}]"), PRIMARY))
            }
            ("seq.unit", [item]) => Some(Written::new(format!("[{}]", self.write(item)?.at(TERNARY)), PRIMARY)),
            ("seq.++", parts) => {
                let items: Option<Vec<String>> = parts
                    .iter()
                    .map(|part| match part.items() {
                        Some([unit, item]) if unit.name() == Some("seq.unit") => Some(self.write(item)?.at(TERNARY)),
                        _ => Some(format!("...{}", self.write(part)?.at(TERNARY))),
                    })
                    .collect();
                Some(Written::new(format!("[{}]", items?.join(", ")), PRIMARY))
            }
            _ => self.named(name, arguments),
        }
    }

    /// The writes over a constant array, last write first, and the value the array holds elsewhere.
    fn array(term: &Term) -> Option<(Vec<(Term, Term)>, Term)> {
        let (mut stores, mut at) = (Vec::new(), term);
        loop {
            let items = at.items()?;
            if items.len() == 4 && items[0].name() == Some("store") {
                stores.push((items[2].clone(), items[3].clone()));
                at = &items[1];
            } else if items.len() == 2 && items[0].name() == Some("const") {
                return Some((stores, items[1].clone()));
            } else {
                return None;
            }
        }
    }

    /// A list the solver printed as an array and a length, as `[1, 2]`.
    fn listed(&self, array: &Term, length: &Term) -> Option<Written> {
        // A negative length is no place at all, as a list's length reads it.
        let length: usize = match length.name() {
            Some(digits) => digits.parse().ok().filter(|length| *length <= 20)?,
            None if length.head() == Some("-") => 0,
            None => return None,
        };
        let (stores, default) = Self::array(array)?;
        let items: Option<Vec<String>> = (0..length)
            .map(|place| {
                let key = Term::atom(&place.to_string());
                let value = stores.iter().find(|(at, _)| *at == key).map_or(&default, |(_, value)| value);
                Some(self.write(value)?.at(TERNARY))
            })
            .collect();

        Some(Written::new(format!("[{}]", items?.join(", ")), PRIMARY))
    }

    /// A map the solver printed as an array of options, as `["a": 1]`.
    fn mapped(&self, array: &Term) -> Option<Written> {
        let (stores, default) = Self::array(array)?;
        if default.name().and_then(|name| name.split('!').next()) != Some("none") {
            return None;
        }
        let mut seen: Vec<&Term> = Vec::new();
        let mut entries = Vec::new();
        for (key, value) in &stores {
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            if let Some([some, held]) = value.items()
                && some.name().and_then(|name| name.split('!').next()) == Some("some")
            {
                entries.push(format!("{}: {}", self.write(key)?.at(TERNARY), self.write(held)?.at(TERNARY)));
            }
        }

        let entries = if entries.is_empty() { ":".to_owned() } else { entries.join(", ") };

        Some(Written::new(format!("[{entries}]"), PRIMARY))
    }

    /// A constructor, a field or a method of the code, applied to `arguments`.
    fn named(&self, name: &str, arguments: &[Term]) -> Option<Written> {
        let plain = name.split('!').next().unwrap_or(name);
        if plain == "some" {
            return self.write(arguments.first()?);
        }
        if let Some(class) = plain.strip_prefix("mk.").or_else(|| plain.strip_suffix(".__construct")) {
            return Some(Written::new(format!("new {}({})", last(class), self.list(arguments)?), PRIMARY));
        }
        if self.fields.contains_key(plain) {
            return Some(Written::new(format!("{}({})", case_name(plain), self.list(arguments)?), PRIMARY));
        }
        let (class, member) = plain.rsplit_once('.')?;
        if class == "Sharp.Int"
            && let [receiver, rest @ ..] = arguments
        {
            let receiver = self.write(receiver)?.at(PRIMARY);
            return Some(Written::new(format!("{receiver}.{member}({})", self.list(rest)?), PRIMARY));
        }
        if member == "op_Equality"
            && let [left, right] = arguments
        {
            let (left, right) = (self.write(left)?.at(EQUALITY), self.write(right)?.at(COMPARISON));
            return Some(Written::new(format!("{left} == {right}"), EQUALITY));
        }
        let receives = self.recursive.get(plain).copied().or_else(|| {
            self.defines.get(plain).map(|(parameters, _)| parameters.first().is_some_and(|first| first == "this"))
        });
        match (receives, arguments) {
            (Some(true), [receiver, rest @ ..]) => {
                let receiver = self.write(receiver)?.at(PRIMARY);
                Some(Written::new(format!("{receiver}.{member}({})", self.list(rest)?), PRIMARY))
            }
            (Some(false), _) => {
                Some(Written::new(format!("{}.{member}({})", last(class), self.list(arguments)?), PRIMARY))
            }
            // A field of a value.
            (None, [value]) => Some(Written::new(format!("{}.{member}", self.write(value)?.at(PRIMARY)), PRIMARY)),
            _ => None,
        }
    }

    fn list(&self, arguments: &[Term]) -> Option<String> {
        let written: Option<Vec<String>> =
            arguments.iter().map(|argument| Some(self.write(argument)?.at(TERNARY))).collect();

        Some(written?.join(", "))
    }

    fn atom(&self, name: &str) -> Option<Written> {
        if let Some(inner) = name.strip_prefix('"').and_then(|name| name.strip_suffix('"')) {
            let text = unescaped(&inner.replace("\"\"", "\""));
            let text = text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
            return Some(Written::new(format!("\"{text}\""), PRIMARY));
        }
        let plain = name.split('!').next().unwrap_or(name);
        if plain == "none" {
            return Some(Written::new("null".to_owned(), PRIMARY));
        }
        if plain == "seq.empty" {
            return Some(Written::new("[]".to_owned(), PRIMARY));
        }
        if let Some(class) = plain.strip_prefix("mk.") {
            return Some(Written::new(format!("new {}()", last(class)), PRIMARY));
        }
        if self.fields.contains_key(plain) {
            return Some(Written::new(case_name(plain), PRIMARY));
        }

        // A value of a type a law knows nothing of, as the solver numbers them.
        if name.contains("!val!") {
            return Some(Written::new("...".to_owned(), PRIMARY));
        }

        Some(Written::new(name.to_owned(), PRIMARY))
    }

    /// The class value `name` of a family, spec section 25, as PHP# writes it: `typeof(Counter.Done)`, or
    /// `typeof(Waiting)` for an implementer of a sealed interface, which is a class of its own.
    fn type_of(&self, name: &str) -> Option<String> {
        let (family, member) = name.split_once(".$Class.")?;
        let member = member.trim_matches(['«', '»']);
        let (namespace, family) = family.rsplit_once('.').unwrap_or(("", family));
        let own = self.fields.contains_key(&format!("mk.{namespace}.{member}"));

        Some(if own { format!("typeof({member})") } else { format!("typeof({family}.{member})") })
    }

    /// The value the solver printed, as PHP# writes it, or as printed where PHP# has no expression for it.
    pub(crate) fn value(&self, printed: &str) -> String {
        let written = read(printed).and_then(|term| self.write(&held(&term)));

        written.map_or_else(|| printed.to_owned(), |written| written.text)
    }

    /// The value of a machine's case as a trace writes it: `Paid(cents: 0)`.
    pub(crate) fn state(&self, printed: &str) -> String {
        let Some(term) = read(printed).map(|term| held(&term)) else {
            return printed.to_owned();
        };
        let (constructor, values) = match term.items() {
            Some([constructor, values @ ..]) => (constructor.name().unwrap_or_default(), values),
            _ => (term.name().unwrap_or_default(), &[][..]),
        };
        let case = last(constructor).to_owned();
        let Some(fields) = self.fields.get(constructor).filter(|fields| !fields.is_empty()) else {
            return case;
        };
        let written: Vec<String> = fields
            .iter()
            .zip(values)
            .map(|(field, value)| {
                let written = self.write(value).map(|value| value.text);
                let value = written.filter(|written| !written.starts_with('[')).unwrap_or_else(|| "…".to_owned());
                format!("{}: {value}", last(field))
            })
            .collect();

        format!("{case}({})", written.join(", "))
    }
}

struct Written {
    text: String,
    binds: u8,
}

impl Written {
    fn new(text: String, binds: u8) -> Written {
        Written { text, binds }
    }

    fn at(&self, binds: u8) -> String {
        if self.binds < binds { format!("({})", self.text) } else { self.text.clone() }
    }
}

/// `term`, a value of the solver's model, as a program can hold it: a field the law reads keeps int's range at the read,
/// which gives 0 for an int outside it, so the value written there is 0.
fn held(term: &Term) -> Term {
    let beyond = |digits: &str, most: u64| {
        digits.bytes().all(|byte| byte.is_ascii_digit())
            && !digits.is_empty()
            && digits.parse::<u64>().map_or(true, |number| number > most)
    };
    match term.items() {
        None if term.name().is_some_and(|name| beyond(name, i64::MAX.unsigned_abs())) => Term::atom("0"),
        None => term.clone(),
        Some([sign, number]) if sign.name() == Some("-") && number.name().is_some() => {
            let small = number.name().is_some_and(|name| !beyond(name, i64::MIN.unsigned_abs()));

            if small { term.clone() } else { Term::atom("0") }
        }
        Some(items) => Term::list(items.iter().map(held).collect()),
    }
}

fn read(printed: &str) -> Option<Term> {
    let terms = super::term::parse(printed).ok()?;

    Some(unlet(terms.first()?, &HashMap::new()))
}

fn names(rows: &Term) -> Vec<String> {
    rows.items().into_iter().flatten().filter_map(|row| row.items()?.first()?.name().map(str::to_owned)).collect()
}

fn last(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(_, last)| last)
}

/// An enum's case as PHP# names it: `Status.Paid`.
fn case_name(constructor: &str) -> String {
    let mut parts: Vec<&str> = constructor.rsplit('.').take(2).collect();
    parts.reverse();

    parts.join(".")
}

fn conjuncts(claim: &Term) -> Vec<Term> {
    match claim.items() {
        Some([and, parts @ ..]) if and.name() == Some("and") => parts.iter().flat_map(conjuncts).collect(),
        _ if claim.name() == Some("true") => Vec::new(),
        _ => vec![claim.clone()],
    }
}

fn tester(constructor: &str, subject: &Term) -> Term {
    let is = Term::list(vec![Term::atom("_"), Term::atom("is"), Term::atom(constructor)]);

    Term::list(vec![is, subject.clone()])
}

/// Whether `condition` holds in the case, when `known` says.
fn decided(condition: &Term, known: &[(Term, bool)]) -> Option<bool> {
    match condition.name() {
        Some("true") => return Some(true),
        Some("false") => return Some(false),
        _ => {}
    }
    if let Some([not, inner]) = condition.items()
        && not.name() == Some("not")
    {
        return decided(inner, known).map(|held| !held);
    }

    known.iter().find(|(held, _)| held == condition).map(|(_, so)| *so)
}

/// `term` with each `let` the solver prints a shared part by in its place.
fn unlet(term: &Term, scope: &HashMap<String, Term>) -> Term {
    let Some(items) = term.items() else {
        return term.name().and_then(|name| scope.get(name)).unwrap_or(term).clone();
    };
    match items {
        [head, rows, body] if head.name() == Some("let") => {
            let mut inner = scope.clone();
            for row in rows.items().into_iter().flatten() {
                if let Some([name, value]) = row.items()
                    && let Some(name) = name.name()
                {
                    inner.insert(name.to_owned(), unlet(value, scope));
                }
            }
            unlet(body, &inner)
        }
        [head, name, _] if head.name() == Some("as") => name.clone(),
        _ => Term::list(items.iter().map(|item| unlet(item, scope)).collect()),
    }
}

/// A string as SMT-LIB writes it, with each `\u{…}` as its character.
pub(super) fn unescaped(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("\\u{") {
        let Some(end) = rest[at..].find('}') else {
            break;
        };
        out.push_str(&rest[..at]);
        match u32::from_str_radix(&rest[at + 3..at + end], 16).ok().and_then(char::from_u32) {
            Some(character) => out.push(character),
            None => out.push_str(&rest[at..=at + end]),
        }
        rest = &rest[at + end + 1..];
    }
    out.push_str(rest);

    out
}
