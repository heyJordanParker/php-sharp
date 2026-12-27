//! PROTOTYPE, never for master: the translation's statements as cvc5 terms, and each law's questions, written to the
//! folder `SHARP_SMT` names.

use crate::translate::names;
use std::collections::HashSet;

use crate::translate::Declaration;
use crate::translate::Law;
use crate::translate::Translation;

pub(crate) const ELSE: &str = "E";
pub(crate) const END: &str = "F";
pub(crate) const THROW: &str = "T";

const PRELUDE: &str = "(set-logic ALL)
(set-option :produce-models true)
(declare-datatype Res (par (A) ((ok (got A)) (thrown))))
(declare-datatype Option (par (A) ((none) (some (val A)))))
(declare-datatype Map (par (K V) ((Map.mk (Map.keys (Seq K)) (Map.values (Seq V))))))
(define-fun int.ofInt ((x Int)) (Res Int)
  (ite (and (<= (- 9223372036854775808) x) (<= x 9223372036854775807)) (ok x) (as thrown (Res Int))))
(define-fun int.add ((x Int) (y Int)) (Res Int) (int.ofInt (+ x y)))
(define-fun int.sub ((x Int) (y Int)) (Res Int) (int.ofInt (- x y)))
(define-fun int.mul ((x Int) (y Int)) (Res Int) (int.ofInt (* x y)))
(declare-sort |Sharp.Any| 0)
(declare-sort |Sharp.Class| 0)
(declare-sort |Sharp.Object| 0)
(define-fun int.neg ((x Int)) (Res Int) (int.ofInt (- x)))
(define-fun int.text ((x Int)) String
  (ite (>= x 0) (str.from_int x) (str.++ \"-\" (str.from_int (- x)))))
(define-fun-rec Sharp.join ((separator String) (list (Seq String)) (at Int)) String\n  (ite (>= at (seq.len list)) \"\"\n    (str.++ (ite (= at 0) \"\" separator) (seq.nth list at) (Sharp.join separator list (+ at 1)))))\n(define-fun int.count ((length Int)) Int (ite (<= length 9223372036854775807) length 9223372036854775807))\n(define-fun max ((a Int) (b Int)) Int (ite (>= a b) a b))
(define-fun int.quot ((x Int) (y Int)) Int (ite (>= x 0) (div x y) (- (div (- x) y))))
(define-fun int.div ((x Int) (y Int)) (Res Int)
  (ite (= y 0) (as thrown (Res Int)) (int.ofInt (int.quot x y))))
(define-fun int.mod ((x Int) (y Int)) (Res Int)
  (ite (= y 0) (as thrown (Res Int)) (ok (ite (>= x 0) (mod x y) (- (mod (- x) y))))))
";

pub(crate) fn int(value: i64) -> String {
    if value < 0 { format!("(- {})", value.unsigned_abs()) } else { value.to_string() }
}

pub(crate) fn apply(parts: &[String]) -> String {
    match parts {
        [only] => only.clone(),
        _ => format!("({})", parts.join(" ")),
    }
}

pub(crate) fn all(terms: &[String]) -> String {
    match terms {
        [] => "true".to_owned(),
        [only] => only.clone(),
        _ => format!("(and {})", terms.join(" ")),
    }
}

/// The value of the arm of `arms`, pairs of a pattern of `subject` and a value, whose pattern `subject` matches: the
/// last arm's where no earlier one does.
pub(crate) fn chosen(subject: &str, arms: &[(String, String)]) -> String {
    let Some(((_, last), earlier)) = arms.split_last() else {
        return "true".to_owned();
    };

    earlier
        .iter()
        .rev()
        .fold(last.clone(), |rest, (pattern, value)| format!("(ite {} {value} {rest})", is(subject, pattern)))
}

/// `define-fun`, or `define-fun-rec` for a definition that uses itself.
pub(crate) fn define(key: &str, binders: &str, sort: &str, term: &str, recursive: bool) -> String {
    let define = if recursive { "define-fun-rec" } else { "define-fun" };

    format!("({define} {key} ({binders}) {sort} {term})")
}

/// `read`, of a value of the sort `domain` named `parameter`: what `read.«$given»` gives of it, of the sort `sort`,
/// where `range` holds of that as `given`, and `empty` elsewhere.
pub(crate) fn kept_read(read: &str, (parameter, domain): (&str, &str), sort: &str, range: &str, empty: &str) -> String {
    let raw = names::member(read, b"$given");
    let binder = format!("({parameter} {domain})");
    // A collection's range is a statement of each element, which the solver reads as a fact of what is read far more
    // easily than as the condition of a choice.
    if sort.starts_with("(Seq ") || sort.starts_with("(Map ") {
        let kept = format!("(let ((given ({raw} {parameter}))) {range})");
        let read_value = format!("({read} {parameter})");
        let variant = std::env::var("SHARP_Z3_VARIANT").unwrap_or_default();
        if variant == "none" {
            return define(read, &binder, sort, &format!("({raw} {parameter})"), false);
        }
        if variant == "ite" {
            let term = format!("(let ((given ({raw} {parameter}))) (ite {range} given {empty}))");

            return define(read, &binder, sort, &term, false);
        }
        if variant == "itep" && range.starts_with("(forall ((") {
            let (head, rest) = range.split_once(" Int)) ").unwrap_or((range, ""));
            let at = head.trim_start_matches("(forall ((");
            let body = rest.strip_suffix(')').unwrap_or(rest);
            let patterned = format!("{head} Int)) (! {body} :pattern ((seq.nth given {at}))))");
            let term = format!("(let ((given ({raw} {parameter}))) (ite {patterned} given {empty}))");

            return define(read, &binder, sort, &term, false);
        }
        if variant == "rec" && sort == "(Seq Int)" {
            let all = names::member(read, b"$all");
            let holds = "(and (<= (- 9223372036854775808) (seq.nth l i)) (<= (seq.nth l i) 9223372036854775807))";
            let term = format!("(let ((given ({raw} {parameter}))) (ite ({all} given 0) given {empty}))");

            return format!(
                "(define-fun-rec {all} ((l (Seq Int)) (i Int)) Bool (ite (< i (seq.len l)) (and {holds} ({all} l (+ i 1))) true))\n{}",
                define(read, &binder, sort, &term, false)
            );
        }
        if variant == "bad" && sort == "(Seq Int)" {
            let (bad, at) = (names::member(read, b"$bad"), names::member(read, b"$at"));
            let held = |index: &str| format!("(seq.nth ({raw} {parameter}) {index})");
            let inside = |index: &str| format!("(and (<= 0 {index}) (< {index} (seq.len ({raw} {parameter}))))");
            let ranged = |index: &str| {
                let value = held(index);
                format!("(and (<= (- 9223372036854775808) {value}) (<= {value} 9223372036854775807))")
            };
            let witness = format!("({at} {parameter})");
            let element = held("kept.at");
            let outside = format!("(and {} (not {}))", inside(&witness), ranged(&witness));
            let each = format!("(=> (and (not ({bad} {parameter})) {}) {})", inside("kept.at"), ranged("kept.at"));
            let term = format!("(ite ({bad} {parameter}) {empty} ({raw} {parameter}))");

            return format!(
                "(declare-fun {bad} ({domain}) Bool)\n(declare-fun {at} ({domain}) Int)\n\
                 (assert (forall ({binder}) (! (=> ({bad} {parameter}) {outside}) :pattern (({bad} {parameter})))))\n\
                 (assert (forall ({binder} (kept.at Int)) (! {each} :pattern ({element}))))\n{}",
                define(read, &binder, sort, &term, false)
            );
        }
        if variant == "nolink" {
            return format!(
                "(declare-fun {read} ({domain}) {sort})\n\
                 (assert (forall ({binder}) (! (let ((given {read_value})) {range}) :pattern ({read_value}))))"
            );
        }

        return format!(
            "(declare-fun {read} ({domain}) {sort})\n\
             (assert (forall ({binder}) (! (let ((given {read_value})) {range}) :pattern ({read_value}))))\n\
             (assert (forall ({binder}) (! (=> {kept} (= {read_value} ({raw} {parameter}))) :pattern ({read_value}))))"
        );
    }
    let term = format!("(let ((given ({raw} {parameter}))) (ite {range} given {empty}))");

    define(read, &binder, sort, &term, false)
}

pub(crate) fn list(elements: &[String], sort: &str) -> String {
    match elements {
        [] => format!("(as seq.empty {sort})"),
        [only] => format!("(seq.unit {only})"),
        _ => format!(
            "(seq.++ {})",
            elements.iter().map(|element| format!("(seq.unit {element})")).collect::<Vec<_>>().join(" ")
        ),
    }
}

/// Whether `term` matches `pattern`: `_`, `some (P)`, `none`, or a constructor, which may name the one pattern its
/// value matches, as `(Shop.Status.order (Shop.Order.Paid ..))`.
/// The place of `key` among the keys of the `Map` `map`, or -1, read into `then` as `at`, with the map as `held`.
fn found(map: &str, key: &str, then: &str) -> String {
    format!(
        "(let ((map.held {map}) (map.key {key})) \
         (let ((map.at (seq.indexof (Map.keys map.held) (seq.unit map.key) 0))) {then}))"
    )
}

/// The value `map` holds for `key`, or `none` of `sort`. A `Map` of nullable values, `nullable`, gives the value it
/// holds itself, so a missing key and a stored null read alike.
pub(crate) fn map_get(map: &str, key: &str, sort: &str, nullable: bool) -> String {
    let held = "(seq.nth (Map.values map.held) map.at)";
    let held = if nullable { held.to_owned() } else { format!("(some {held})") };

    found(map, key, &format!("(ite (>= map.at 0) {held} (as none {sort}))"))
}

/// The `Map` `map` with `value` for `key`: in the place of an equal key, or added last.
pub(crate) fn map_set(map: &str, key: &str, value: &str) -> String {
    let then = format!(
        "(ite (>= map.at 0) \
         (Map.mk (Map.keys map.held) (seq.update (Map.values map.held) map.at (seq.unit {value}))) \
         (Map.mk (seq.++ (Map.keys map.held) (seq.unit map.key)) (seq.++ (Map.values map.held) (seq.unit {value}))))"
    );

    found(map, key, &then)
}

/// The `Map` `map` with each entry of `more` set in turn.
pub(crate) fn map_merge(map: &str, more: &str, key: &str, value: &str) -> String {
    let sort = format!("(Map {key} {value})");
    let set = map_set("map.base", "(seq.nth (Map.keys map.more) map.next)", "(seq.nth (Map.values map.more) map.next)");

    recursive(
        |function| {
            format!(
                "(define-fun-rec {function} ((map.base {sort}) (map.more {sort}) (map.next Int)) {sort} \
                 (ite (>= map.next (seq.len (Map.keys map.more))) map.base ({function} {set} map.more (+ map.next 1))))"
            )
        },
        |function| format!("({function} {map} {more} 0)"),
    )
}

/// That no two keys of the `Map` `map` are equal.
pub(crate) fn map_distinct(map: &str) -> String {
    format!(
        "(forall ((map.i Int) (map.j Int)) \
         (=> (and (<= 0 map.i) (< map.i map.j) (< map.j (seq.len (Map.keys {map})))) \
         (distinct (seq.nth (Map.keys {map}) map.i) (seq.nth (Map.keys {map}) map.j))))"
    )
}

pub(crate) fn is(term: &str, pattern: &str) -> String {
    let pattern = pattern.strip_prefix('(').and_then(|inner| inner.strip_suffix(')')).unwrap_or(pattern);
    if pattern == "_" {
        return "true".to_owned();
    }

    let (case, inner) = pattern.split_once(' ').unwrap_or((pattern, ""));
    let test = format!("((_ is {case}) {term})");

    match inner {
        "" | "_" | ".." => test,
        inner if case == "some" => all(&[test, is(&format!("(val {term})"), inner)]),
        inner => all(&[test, is(&format!("({case}.value {term})"), inner)]),
    }
}

pub(crate) fn r#let(name: &str, value: &str) -> String {
    format!("L\t{name}\t{value}")
}

pub(crate) fn bind(name: &str, effect: &str) -> String {
    format!("B\t{name}\t{effect}")
}

pub(crate) fn ret(value: &str) -> String {
    format!("R\t{value}")
}

pub(crate) fn pure(value: &str) -> String {
    format!("P\t{value}")
}

pub(crate) fn branch(condition: &str) -> String {
    format!("I\t{condition}")
}

pub(crate) fn block(name: &str, sort: &str) -> String {
    format!("D\t{name}\t{sort}")
}

pub(crate) fn pure_term(line: &str) -> Option<&str> {
    line.strip_prefix("P\t")
}

/// The one term the statements of a body compute, a value or a throw.
pub(crate) fn fold(lines: &[String], sort: &str) -> String {
    let thrown = format!("(as thrown (Res {sort}))");
    let next = |lines: &[String]| fold(lines, sort);
    let Some((line, rest)) = lines.split_first() else {
        return "(ok unit)".to_owned();
    };
    let mut fields = line.split('\t');
    let tag = fields.next().unwrap_or_default();
    let first = fields.next().unwrap_or_default();
    let second = fields.next().unwrap_or_default();
    match tag {
        "L" => format!("(let (({first} {second})) {})", next(rest)),
        "B" => format!("(match {second} (((ok {first}) {}) (thrown {thrown})))", next(rest)),
        "R" | "P" => format!("(ok {first})"),
        "T" => thrown,
        "I" => {
            let (then, otherwise, after) = split(rest);
            let otherwise = otherwise.unwrap_or_default();
            let then: Vec<String> = then.iter().chain(after).cloned().collect();
            let otherwise: Vec<String> = otherwise.iter().chain(after).cloned().collect();
            format!("(ite {first} {} {})", next(&then), next(&otherwise))
        }
        "D" => {
            let (inner, _, after) = split(rest);
            format!("(match {} (((ok {first}) {}) (thrown {thrown})))", fold(inner, second), next(after))
        }
        _ => format!("(unsupported {line})"),
    }
}

/// The lines of a block up to its `ELSE`, those after it, and the lines after its `END`.
fn split(lines: &[String]) -> (&[String], Option<&[String]>, &[String]) {
    let (mut depth, mut middle) = (0usize, None);
    for (at, line) in lines.iter().enumerate() {
        if line.starts_with("I\t") || line.starts_with("D\t") {
            depth += 1;
        } else if line == ELSE && depth == 0 {
            middle = Some(at);
        } else if line == END {
            if depth == 0 {
                return match middle {
                    Some(middle) => (&lines[..middle], Some(&lines[middle + 1..at]), &lines[at + 1..]),
                    None => (&lines[..at], None, &lines[at + 1..]),
                };
            }
            depth -= 1;
        }
    }

    (lines, None, &[])
}

/// Whether the computed `term` is true, `or` when its computation throws.
pub(crate) fn holds(term: &str, or: bool) -> String {
    format!("(match {term} (((ok holds) holds) (thrown {or})))")
}

/// The term `call` of the recursive function `define` makes of a name its own text gives, marked so the written question
/// declares it before the text that calls it.
pub(crate) fn recursive(define: impl Fn(&str) -> String, call: impl Fn(&str) -> String) -> String {
    let mut hasher = std::hash::DefaultHasher::new();
    std::hash::Hasher::write(&mut hasher, define("").as_bytes());
    let name = format!("«$lambda.{:x}»", std::hash::Hasher::finish(&hasher));

    format!("\u{1}{}\u{2}{}", define(&name), call(&name))
}

/// The function of the engine `name` names applied to `arguments`, each with its sort, giving a `result`: nothing is
/// known of it but that equal arguments give equal results.
pub(crate) fn opaque(name: &str, arguments: &[(String, String)], result: &str) -> String {
    let sorts: Vec<&str> = arguments.iter().map(|(sort, _)| sort.as_str()).collect();

    recursive(
        |function| format!("(declare-fun {function} ({}) {result}) ; {name}", sorts.join(" ")),
        |function| {
            apply(
                &std::iter::once(function.to_owned())
                    .chain(arguments.iter().map(|(_, term)| term.clone()))
                    .collect::<Vec<_>>(),
            )
        },
    )
}

/// `text` with each definition it marks on a line of its own before it, an inner one before the one that calls it.
fn hoisted(text: &str) -> String {
    let (mut rest, mut definitions) = (text.to_owned(), Vec::new());
    while let Some(end) = rest.find('\u{2}') {
        let Some(start) = rest[..end].rfind('\u{1}') else {
            unreachable!("a marked definition has a start");
        };
        definitions.push(rest[start + 1..end].to_owned());
        rest.replace_range(start..=end, "");
    }
    definitions.push(rest);

    definitions.join("\n")
}

/// A declaration as the solver reads it: its name, the names it uses, and its commands, each refused construct a
/// comment above them.
pub(crate) fn declaration(declaration: &Declaration) -> (String, Vec<String>, String) {
    let hoisted_text = hoisted(&declaration.text);
    let text: Vec<&str> = hoisted_text
        .lines()
        .take_while(|line| !["protected", "instance", "@[", "mutual"].iter().any(|lean| line.starts_with(lean)))
        .collect();
    let refused = declaration.unmodeled.iter().map(|construct| format!("; refused: {}\n", construct.what));

    (
        plain(&declaration.key),
        declaration.uses.iter().map(|used| plain(&used.key)).collect(),
        format!("{}{}", refused.collect::<String>(), quote(&text.join("\n"))),
    )
}

/// A law's questions as the solver reads them: the names they use, and one scope for each case.
pub(crate) fn questions(law: &Law) -> (Vec<String>, String) {
    let used = law.proof.uses.iter().map(|used| &used.key).chain([&law.statement]).map(|key| plain(key)).collect();
    let cases: String =
        law.proof.closes.iter().map(|case| format!("(push 1)\n{case}\n(check-sat)\n(pop 1)\n")).collect();

    (used, quote(&hoisted(&cases)))
}

pub(crate) fn plain(key: &str) -> String {
    quote(key).replace('|', "")
}

pub(crate) fn write(translation: &Translation) {
    let Some(folder) = std::env::var_os("SHARP_SMT") else {
        return;
    };
    let folder = std::path::Path::new(&folder);
    for held in &translation.declarations {
        let (key, uses, text) = declaration(held);
        let _ = std::fs::write(folder.join(format!("{key}.decl")), format!("{}\n{text}", uses.join("\t")));
    }
}

pub(crate) fn processor_nanoseconds() -> u64 {
    let read = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
    read.split(' ').next().and_then(|first| first.parse().ok()).unwrap_or_default()
}

pub(crate) fn record_processor_time(started: u64) {
    let Some(folder) = std::env::var_os("SHARP_SMT") else {
        return;
    };
    let spent = processor_nanoseconds().saturating_sub(started);
    let path = std::path::Path::new(&folder).join("cpu");
    let file = std::fs::OpenOptions::new().create(true).append(true).open(path);
    let _ = file.and_then(|mut file| std::io::Write::write_all(&mut file, format!("{spent}\n").as_bytes()));
}

pub(crate) fn prelude() -> &'static str {
    PRELUDE
}

/// Writes each Lean name, `«App».«Money».add`, as the solver's symbol `|App.Money.add|`.
fn quote(text: &str) -> String {
    let mut out = String::new();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '«' {
            out.push(character);
            continue;
        }
        if characters.peek() == Some(&'$') {
            characters.next();
            out.push_str("t.");
            for inner in characters.by_ref() {
                if inner == '»' {
                    break;
                }
                out.push(inner);
            }
            continue;
        }
        out.push('|');
        for inner in characters.by_ref() {
            if inner == '»' {
                break;
            }
            out.push(inner);
        }
        while characters.peek() == Some(&'.') {
            out.push('.');
            characters.next();
            if characters.peek() == Some(&'«') {
                characters.next();
                for inner in characters.by_ref() {
                    if inner == '»' {
                        break;
                    }
                    out.push(inner);
                }
            } else {
                while characters.peek().is_some_and(|next| next.is_alphanumeric() || *next == '_' || *next == '$') {
                    out.extend(characters.next());
                }
            }
        }
        out.push('|');
    }

    out
}
