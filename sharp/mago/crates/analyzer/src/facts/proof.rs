//! Whether what a path knows gives a test, and the report of a call that shows none.

use std::collections::BTreeMap;

use mago_codex::condition::Term;
use mago_codex::condition::takes;
use mago_codex::metadata::flags::MetadataFlags;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_names::binding::Binding;
use mago_names::binding::LocalKind;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArrayAccess;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::Expression;
use mago_word::Word;
use mago_word::word;

use super::Facts;
use super::Path;
use super::bare;
use super::class_of;
use super::counts;
use super::declaring;
use super::omega;
use super::omega::Linear;
use super::passed;
use super::same_kind;
use crate::code::IssueCode;

/// The most ways a test is split before it is left unshown.
const WAYS: usize = 128;
/// How deep a call of a call is read as what it gives.
const INLINED: usize = 8;

/// One thing that holds: an inequality, or a test and whether it is true.
#[derive(Debug, Clone)]
enum Holds {
    Number(Linear),
    Test(Term, bool),
}

/// The ways a test holds: one of these lists, each of which holds whole. None when there are too many.
type Ways = Option<Vec<Vec<Holds>>>;

/// A constant's value.
#[derive(Debug, PartialEq)]
enum Value {
    Int(i128),
    Float(f64),
    Bool(bool),
    Text(Vec<u8>),
    Null,
}

fn binary(operator: &[u8], left: Term, right: Term) -> Term {
    Term::Binary { operator: word(operator), left: Box::new(left), right: Box::new(right) }
}

fn both(first: Ways, second: Ways) -> Ways {
    let (first, second) = (first?, second?);
    if first.len() * second.len() > WAYS {
        return None;
    }

    Some(
        first
            .iter()
            .flat_map(|left| {
                second.iter().map(move |right| left.iter().chain(right.iter()).cloned().collect::<Vec<_>>())
            })
            .collect(),
    )
}

fn either(first: Ways, second: Ways) -> Ways {
    let (mut first, second) = (first?, second?);
    first.extend(second);

    (first.len() <= WAYS).then_some(first)
}

/// The parts of `test` that `&&` joins.
fn joined(test: &Term) -> Vec<Term> {
    match test {
        Term::Binary { operator, left, right } if matches!(operator.as_bytes(), b"&&" | b"and") => {
            let mut parts = joined(left);
            parts.extend(joined(right));

            parts
        }
        test => vec![test.clone()],
    }
}

impl Path<'_, '_, '_> {
    /// The type of the value `term` gives, as far as the code and the codebase say.
    fn type_of(&self, term: &Term) -> Option<mago_codex::ttype::union::TUnion> {
        use mago_codex::ttype::get_int;
        use mago_codex::ttype::get_list;
        use mago_codex::ttype::get_mixed;
        use mago_codex::ttype::get_named_object;
        use mago_codex::ttype::get_string;

        if let Some(found) = self.types.get(term) {
            return Some((**found).clone());
        }

        match term {
            Term::Int(_) => Some(get_int()),
            Term::Literal(written) if matches!(written.as_bytes().first(), Some(b'"' | b'\'' | b'`')) => {
                Some(get_string())
            }
            Term::List(_) => Some(get_list(get_mixed())),
            Term::This => self.class.map(|class| get_named_object(class, None)),
            Term::Property { object, name } => {
                let class = self.type_of(object).as_ref().and_then(class_of)?;
                let property = word([b"$", name.as_bytes()].concat());

                self.context.codebase.get_property_type(class, property).cloned()
            }
            count if counts(count) => Some(get_int()),
            Term::Call { object, class, name, arguments } => {
                let (method, _) = self.method(object.as_deref(), *class, *name, arguments)?;

                self.context
                    .codebase
                    .get_method(method.get_class_name(), method.get_method_name())?
                    .return_type_metadata
                    .as_ref()
                    .map(|returned| returned.type_union.clone())
            }
            Term::Unary { operand, .. } => self.type_of(operand),
            Term::Binary { operator, left, right } if matches!(operator.as_bytes(), b"+" | b"-" | b"*" | b"%") => {
                (self.is_int(left) && self.is_int(right)).then(get_int)
            }
            _ => None,
        }
    }

    /// Whether `term` is a lambda, or a value of a type that holds no `null`.
    fn never_null(&self, term: &Term) -> bool {
        matches!(term, Term::Lambda { .. })
            || self.type_of(term).is_some_and(|found| !found.is_nullable() && !found.is_mixed())
    }

    fn is_int(&self, term: &Term) -> bool {
        matches!(term, Term::Int(_)) || self.type_of(term).is_some_and(|found| found.is_int())
    }

    /// The method a call runs, and what it passes, with the receiver first for an extension member.
    fn method(
        &self,
        object: Option<&Term>,
        class: Option<Word>,
        name: Word,
        arguments: &[Term],
    ) -> Option<(mago_codex::identifier::method::MethodIdentifier, Vec<Term>)> {
        if let Some(class) = class {
            return Some((declaring(self.context, class, name)?, arguments.to_vec()));
        }

        let object = object?;
        let found = self.type_of(object)?;
        if let Some(class) = class_of(&found)
            && let Some(method) = declaring(self.context, class, name)
        {
            return Some((method, arguments.to_vec()));
        }

        let codebase = self.context.codebase;
        let members = codebase.extensions.get(&name)?;
        let member = members.iter().map(|(_, member)| member).find(|member| {
            codebase
                .get_method(member.get_class_name(), member.get_method_name())
                .and_then(|method| method.parameters.first())
                .and_then(|receiver| receiver.get_type_metadata())
                .is_some_and(|receiver| same_kind(&found, &receiver.type_union))
        })?;

        Some((*member, std::iter::once(object.clone()).chain(arguments.iter().cloned()).collect()))
    }

    /// Whether a class below `class` declares `method` again, so a call may run another.
    fn replaced(&self, class: Word, method: Word) -> bool {
        self.replacements(class, method).is_none_or(|mut replacements| replacements.next().is_some())
    }

    /// The classes below `class` that declare `method` again, or None when `class` is unknown.
    fn replacements(&self, class: Word, method: Word) -> Option<impl Iterator<Item = (Word, Word)> + '_> {
        let codebase = self.context.codebase;
        let class = codebase.get_class_like(class)?;
        let key = class.method_key(method);

        Some(
            codebase
                .all_class_like_descendants
                .get(&class.name)
                .into_iter()
                .flatten()
                .filter(move |below| codebase.get_class_like(**below).is_some_and(|below| below.methods.contains(&key)))
                .map(move |below| (*below, key)),
        )
    }

    /// What a call of `method` on `class` passes at `place` when it leaves it out, where every method it may run
    /// gives the same plain default.
    fn default_of(&self, class: Word, method: Word, place: usize) -> Option<Term> {
        let codebase = self.context.codebase;
        let run = declaring(self.context, class, method)?;
        let given = |class: Word, method: Word| codebase.get_method(class, method)?.defaults.get(place)?.clone();
        let default = given(run.get_class_name(), run.get_method_name())?;
        if default.holds(&mut |part| matches!(part, Term::Unknown(_))) {
            return None;
        }
        // `new` runs the constructor of the class it names.
        let exact = method.as_bytes().eq_ignore_ascii_case(b"__construct");
        let same =
            exact || self.replacements(class, method)?.all(|(below, key)| given(below, key).as_ref() == Some(&default));

        same.then_some(default)
    }

    /// `term` with each call of a method that is one expression, and that no class replaces, read as what it gives.
    pub(super) fn normal(&self, term: &Term) -> Term {
        self.normal_at(term, 0)
    }

    fn normal_at(&self, term: &Term, depth: usize) -> Term {
        term.replaced(&mut |part| {
            match part {
                Term::Conditional { condition, then, otherwise } => {
                    return match Self::value(&self.normal_at(condition, depth)) {
                        Some(Value::Bool(holds)) => Some(self.normal_at(if holds { then } else { otherwise }, depth)),
                        _ => None,
                    };
                }
                Term::Binary { operator, left, right } if operator.as_bytes() == b"??" => {
                    let value = self.normal_at(left, depth);
                    if Self::value(&value) == Some(Value::Null) {
                        return Some(self.normal_at(right, depth));
                    }
                    let present = Self::value(&value).is_some()
                        || self.type_of(&value).is_some_and(|found| !found.is_nullable() && !found.is_mixed());

                    return present.then_some(value);
                }
                _ => {}
            }
            let Term::Call { object, class, name, arguments } = part else {
                return None;
            };
            let object = object.as_deref().map(|object| self.normal_at(object, depth));
            let arguments: Vec<Term> = arguments.iter().map(|argument| self.normal_at(argument, depth)).collect();
            let kept = || Term::Call {
                object: object.clone().map(Box::new),
                class: *class,
                name: *name,
                arguments: arguments.clone(),
            };
            if depth >= INLINED {
                return Some(kept());
            }
            if let Some(holds) = self.each_of_a_list(object.as_ref(), *name, &arguments, depth) {
                return Some(Term::Literal(word(if holds { b"true".as_slice() } else { b"false".as_slice() })));
            }
            let Some((method, mut passed)) = self.method(object.as_ref(), *class, *name, &arguments) else {
                return Some(kept());
            };
            let codebase = self.context.codebase;
            let inline = codebase
                .get_method(method.get_class_name(), method.get_method_name())
                .filter(|metadata| !metadata.method_metadata.as_ref().is_some_and(|method| method.is_abstract))
                .and_then(|metadata| metadata.inline.as_deref());
            let Some(inline) = inline.filter(|_| !self.replaced(method.get_class_name(), method.get_method_name()))
            else {
                return Some(kept());
            };
            while let Some(default) = self.default_of(method.get_class_name(), method.get_method_name(), passed.len()) {
                passed.push(default);
            }
            let this = object.clone().unwrap_or(Term::Unknown(0));
            let given = inline.called_with(&this, &passed);
            if given.holds(&mut |part| matches!(part, Term::Unknown(_))) {
                return Some(kept());
            }

            Some(self.normal_at(&given, depth + 1))
        })
    }

    /// What `all` of a written list gives, where each element's test is constant.
    fn each_of_a_list(&self, object: Option<&Term>, name: Word, arguments: &[Term], depth: usize) -> Option<bool> {
        let (Some(Term::List(elements)), b"all", [Term::Lambda { level, body }]) = (object, name.as_bytes(), arguments)
        else {
            return None;
        };
        let mut all = true;
        for element in elements {
            let tested = body.replaced(&mut |part| match part {
                Term::Bound { level: bound, place: 0 } if bound == level => Some(element.clone()),
                _ => None,
            });
            let Some(Value::Bool(holds)) = Self::value(&self.normal_at(&tested, depth + 1)) else {
                return None;
            };
            all &= holds;
        }

        Some(all)
    }

    /// Whether running `term`, a call read by [`Self::normal`], may write something.
    pub(super) fn writes(&self, term: &Term) -> bool {
        term.holds(&mut |part| matches!(part, Term::Call { .. } | Term::Unknown(_)) && !counts(part))
    }

    /// Whether what `term` gives may change without a write to a local it names.
    pub(super) fn changes(&self, term: &Term) -> bool {
        self.writes(term)
            || term.holds(&mut |part| {
                let Term::Property { object, name } = part else {
                    return false;
                };
                let property = self.type_of(object).as_ref().and_then(class_of).and_then(|class| {
                    self.context.codebase.get_declaring_property(class, word([b"$", name.as_bytes()].concat()))
                });

                !property.is_some_and(|property| property.flags.contains(MetadataFlags::READONLY))
            })
    }

    fn value(term: &Term) -> Option<Value> {
        match term {
            Term::Int(value) => Some(Value::Int(i128::from(*value))),
            Term::Literal(written) => {
                let written = written.as_bytes();
                match written {
                    b"true" => Some(Value::Bool(true)),
                    b"false" => Some(Value::Bool(false)),
                    b"null" => Some(Value::Null),
                    [b'0'..=b'9', ..] => {
                        std::str::from_utf8(written).ok()?.replace('_', "").parse().ok().map(Value::Float)
                    }
                    [quote @ (b'"' | b'\'' | b'`'), text @ .., end]
                        if quote == end && !text.iter().any(|byte| matches!(byte, b'\\' | b'$')) =>
                    {
                        Some(Value::Text(text.to_vec()))
                    }
                    _ => None,
                }
            }
            Term::Call { object: None, class: None, name, arguments } => {
                match (name.as_bytes(), arguments.as_slice()) {
                    (b"count", [Term::List(elements)]) => Some(Value::Int(elements.len() as i128)),
                    (b"strlen", [text]) => match Self::value(text)? {
                        Value::Text(text) => Some(Value::Int(text.len() as i128)),
                        _ => None,
                    },
                    (b"mb_strlen", [text, _]) => match Self::value(text)? {
                        Value::Text(text) => Some(Value::Int(std::str::from_utf8(&text).ok()?.chars().count() as i128)),
                        _ => None,
                    },
                    (b"str_contains", [text, part]) => match (Self::value(text)?, Self::value(part)?) {
                        (Value::Text(text), Value::Text(part)) => {
                            Some(Value::Bool(part.is_empty() || text.windows(part.len()).any(|window| window == part)))
                        }
                        _ => None,
                    },
                    _ => None,
                }
            }
            Term::Is { subject, pattern } => {
                let value = Self::value(subject)?;
                let (kind, negated) =
                    pattern.as_bytes().strip_prefix(b"not ").map_or((pattern.as_bytes(), false), |kind| (kind, true));
                let matches = match kind {
                    b"null" => value == Value::Null,
                    b"bool" => matches!(value, Value::Bool(_)),
                    b"float" => matches!(value, Value::Float(_)),
                    b"int" => matches!(value, Value::Int(_)),
                    b"string" => matches!(value, Value::Text(_)),
                    _ => return None,
                };

                Some(Value::Bool(matches != negated))
            }
            Term::Unary { operator, operand } => match (operator.as_bytes(), Self::value(operand)?) {
                (b"!" | b"not", Value::Bool(value)) => Some(Value::Bool(!value)),
                (b"-", Value::Float(value)) => Some(Value::Float(-value)),
                _ => None,
            },
            Term::Conditional { condition, then, otherwise } => match Self::value(condition)? {
                Value::Bool(holds) => Self::value(if holds { then } else { otherwise }),
                _ => None,
            },
            Term::Binary { operator, left, right } => {
                let (left, right) = (Self::value(left)?, Self::value(right)?);
                match (operator.as_bytes(), left, right) {
                    (b"==" | b"===", left, right) => Some(Value::Bool(left == right)),
                    (b"!=" | b"!==", left, right) => Some(Value::Bool(left != right)),
                    (b"+", Value::Int(left), Value::Int(right)) => left.checked_add(right).map(Value::Int),
                    (b"-", Value::Int(left), Value::Int(right)) => left.checked_sub(right).map(Value::Int),
                    (b"*", Value::Int(left), Value::Int(right)) => left.checked_mul(right).map(Value::Int),
                    (b"%", Value::Int(left), Value::Int(right)) => left.checked_rem(right).map(Value::Int),
                    (b"&&" | b"and", Value::Bool(left), Value::Bool(right)) => Some(Value::Bool(left && right)),
                    (b"||" | b"or", Value::Bool(left), Value::Bool(right)) => Some(Value::Bool(left || right)),
                    (b"<", Value::Float(left), Value::Float(right)) => Some(Value::Bool(left < right)),
                    (b"<=", Value::Float(left), Value::Float(right)) => Some(Value::Bool(left <= right)),
                    (b">", Value::Float(left), Value::Float(right)) => Some(Value::Bool(left > right)),
                    (b">=", Value::Float(left), Value::Float(right)) => Some(Value::Bool(left >= right)),
                    (b"<", Value::Int(left), Value::Int(right)) => Some(Value::Bool(left < right)),
                    (b"<=", Value::Int(left), Value::Int(right)) => Some(Value::Bool(left <= right)),
                    (b">", Value::Int(left), Value::Int(right)) => Some(Value::Bool(left > right)),
                    (b">=", Value::Int(left), Value::Int(right)) => Some(Value::Bool(left >= right)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// `term` as a sum of whole numbers, each times a constant, plus a constant, or None when it is no whole number.
    fn sum(&self, term: &Term, variables: &mut Vec<Term>) -> Option<Linear> {
        if let Some(Value::Int(constant)) = Self::value(term) {
            return Some(Linear { terms: BTreeMap::new(), constant });
        }

        match term {
            Term::Binary { operator, left, right } if matches!(operator.as_bytes(), b"+" | b"-") => {
                let factor = if operator.as_bytes() == b"+" { 1 } else { -1 };
                let left = self.sum(left, variables)?;

                left.combined(1, &self.sum(right, variables)?, factor)
            }
            Term::Binary { operator, left, right } if operator.as_bytes() == b"*" => {
                let (left, right) = (self.sum(left, variables)?, self.sum(right, variables)?);
                let (constant, sum) = if left.terms.is_empty() {
                    (left.constant, right)
                } else if right.terms.is_empty() {
                    (right.constant, left)
                } else {
                    return self.variable(term, variables);
                };

                sum.combined(constant, &Linear::default(), 0)
            }
            Term::Unary { operator, operand } if operator.as_bytes() == b"-" => {
                self.sum(operand, variables)?.combined(-1, &Linear::default(), 0)
            }
            term => self.variable(term, variables),
        }
    }

    fn variable(&self, term: &Term, variables: &mut Vec<Term>) -> Option<Linear> {
        if !self.is_int(term) {
            return None;
        }

        let place = variables.iter().position(|known| known == term).unwrap_or_else(|| {
            variables.push(term.clone());

            variables.len() - 1
        });

        Some(Linear { terms: BTreeMap::from([(place, 1)]), constant: 0 })
    }

    /// The ways `test` is `holds`.
    fn ways(&self, test: &Term, holds: bool, variables: &mut Vec<Term>) -> Ways {
        if let Some(Value::Bool(value)) = Self::value(test) {
            return Some(if value == holds { vec![Vec::new()] } else { Vec::new() });
        }

        match test {
            Term::Unary { operator, operand } if matches!(operator.as_bytes(), b"!" | b"not") => {
                self.ways(operand, !holds, variables)
            }
            Term::Binary { operator, left, right } => {
                let and = matches!(operator.as_bytes(), b"&&" | b"and");
                if and || matches!(operator.as_bytes(), b"||" | b"or") {
                    let (first, second) = (self.ways(left, holds, variables), self.ways(right, holds, variables));

                    return if and == holds { both(first, second) } else { either(first, second) };
                }

                self.compared(operator.as_bytes(), left, right, holds, variables)
                    .unwrap_or_else(|| Some(vec![vec![Holds::Test(test.clone(), holds)]]))
            }
            Term::Conditional { condition, then, otherwise } => either(
                both(self.ways(condition, true, variables), self.ways(then, holds, variables)),
                both(self.ways(condition, false, variables), self.ways(otherwise, holds, variables)),
            ),
            test => Some(vec![vec![Holds::Test(test.clone(), holds)]]),
        }
    }

    /// The ways a comparison is `holds`: inequalities for whole numbers, and one test of equality for other values.
    fn compared(
        &self,
        operator: &[u8],
        left: &Term,
        right: &Term,
        holds: bool,
        variables: &mut Vec<Term>,
    ) -> Option<Ways> {
        let equality = match operator {
            b"==" | b"===" => Some(holds),
            b"!=" | b"!==" => Some(!holds),
            b"<" | b"<=" | b">" | b">=" => None,
            _ => return None,
        };
        // What is never null is never equal to `null`.
        let is_null = |term: &Term| matches!(term, Term::Literal(written) if written.as_bytes() == b"null");
        if let Some(equal) = equality
            && is_null(left) != is_null(right)
            && self.never_null(if is_null(right) { left } else { right })
        {
            return Some(Some(if equal { Vec::new() } else { vec![Vec::new()] }));
        }
        let sides = self.sum(left, variables).zip(self.sum(right, variables));
        let Some((left_sum, right_sum)) = sides else {
            let equal = equality?;
            // One order for both ways an equality is written.
            let (first, second) =
                if format!("{left:?}") <= format!("{right:?}") { (left, right) } else { (right, left) };

            return Some(Some(vec![vec![Holds::Test(binary(b"==", first.clone(), second.clone()), equal)]]));
        };

        // `more` is `left - right`.
        let more = left_sum.combined(1, &right_sum, -1)?;
        let at_least = |factor: i128, above: i128| {
            let mut row = more.combined(factor, &Linear::default(), 0)?;
            row.constant -= above;

            Some(Holds::Number(row))
        };
        let way = |rows: Vec<Option<Holds>>| rows.into_iter().collect::<Option<Vec<_>>>();
        let ways = match (equality, operator, holds) {
            (Some(true), ..) => vec![way(vec![at_least(1, 0), at_least(-1, 0)])?],
            (Some(false), ..) => vec![way(vec![at_least(1, 1)])?, way(vec![at_least(-1, 1)])?],
            (None, b"<", true) | (None, b">=", false) => vec![way(vec![at_least(-1, 1)])?],
            (None, b"<=", true) | (None, b">", false) => vec![way(vec![at_least(-1, 0)])?],
            (None, b">", true) | (None, b"<=", false) => vec![way(vec![at_least(1, 1)])?],
            _ => vec![way(vec![at_least(1, 0)])?],
        };

        Some(Some(ways))
    }

    /// Whether the things of `way` can't all hold.
    fn impossible(way: &[Holds]) -> bool {
        let contradicts = |test: &Term, holds: bool| {
            way.iter().any(|other| matches!(other, Holds::Test(same, other) if *other != holds && same == test))
        };
        if way.iter().any(|one| matches!(one, Holds::Test(test, holds) if contradicts(test, *holds))) {
            return true;
        }

        let rows: Vec<Linear> = way
            .iter()
            .filter_map(|one| match one {
                Holds::Number(row) => Some(row.clone()),
                Holds::Test(..) => None,
            })
            .collect();

        !rows.is_empty() && !omega::satisfiable(rows)
    }

    /// What the constructor of each object a test names states of it, for a property that never changes.
    fn stated(&self, tests: &[Term]) -> Vec<Term> {
        let mut objects: Vec<Term> = Vec::new();
        for test in tests {
            test.holds(&mut |part| {
                if let Term::Property { object, .. } = part
                    && !objects.contains(object)
                {
                    objects.push((**object).clone());
                }

                false
            });
        }

        let codebase = self.context.codebase;
        let mut stated = Vec::new();
        for object in objects {
            let Some(class) = self.type_of(&object).as_ref().and_then(class_of) else {
                continue;
            };
            let Some(constructor) = takes(codebase, class, word(b"__construct"))
                .first()
                .and_then(|taken| codebase.get_method(taken.get_class_name(), taken.get_method_name()))
            else {
                continue;
            };
            let Some(condition) = constructor.condition.as_deref() else {
                continue;
            };
            for part in joined(condition) {
                // A parameter the constructor keeps in a property that never changes reads as that property.
                let mut lost = false;
                let kept =
                    part.replaced(&mut |part| match part {
                        Term::This => Some(object.clone()),
                        Term::Parameter(place) => {
                            let property = constructor.parameters.get(*place as usize).and_then(|parameter| {
                                let name = parameter.name.0;
                                let property = codebase.get_declaring_property(class, name)?;

                                property.flags.contains(MetadataFlags::READONLY).then(|| word(bare(name)))
                            });
                            lost |= property.is_none();

                            Some(property.map_or(Term::Unknown(0), |name| Term::Property {
                                object: Box::new(object.clone()),
                                name,
                            }))
                        }
                        _ => None,
                    });
                if !lost && !self.changes(&self.normal(&kept)) {
                    stated.push(kept);
                }
            }
        }

        stated
    }

    /// Whether what `facts` knows gives `goal`.
    fn gives(&self, facts: &Facts, goal: &Term) -> bool {
        let value = |term: &Term| {
            term.replaced(&mut |part| match part {
                Term::Local { declaration, .. } => {
                    facts.values.iter().find(|(local, _)| local == declaration).map(|(_, value)| value.clone())
                }
                _ => None,
            })
        };
        let goal = self.normal(&value(goal));
        let mut known: Vec<(Term, bool)> =
            facts.known.iter().map(|(test, holds)| (self.normal(&value(test)), *holds)).collect();
        let named: Vec<Term> = known.iter().map(|(test, _)| test.clone()).chain([goal.clone()]).collect();
        known.extend(self.stated(&named).into_iter().map(|test| (self.normal(&value(&test)), true)));

        let mut variables = Vec::new();
        let Some(mut ways) = self.ways(&goal, false, &mut variables) else {
            return false;
        };
        for (test, holds) in &known {
            ways.retain(|way| !Self::impossible(way));
            if ways.is_empty() {
                return true;
            }
            // A fact with too many ways to split is left out, which only leaves more to show.
            let with = both(Some(ways.clone()), self.ways(test, *holds, &mut variables));
            if let Some(with) = with {
                ways = with;
            }
        }

        // No count is below zero.
        let counted: Vec<Holds> = variables
            .iter()
            .enumerate()
            .filter(|(_, variable)| counts(variable))
            .map(|(place, _)| Holds::Number(Linear { terms: BTreeMap::from([(place, 1)]), constant: 0 }))
            .collect();

        ways.iter().all(|way| Self::impossible(&[way.as_slice(), counted.as_slice()].concat()))
    }

    /// Refuses the call of `method` on `class` at `span` unless `facts` give what it takes.
    pub(super) fn check<'arena>(
        &mut self,
        class: Word,
        method: Word,
        object: Option<&Expression<'arena>>,
        arguments: &[Argument<'arena>],
        span: Span,
        facts: &Facts,
    ) where
        Self: TermOf<'arena>,
    {
        let codebase = self.context.codebase;
        let name = method;
        let taken = takes(codebase, class, method);
        if taken.is_empty() {
            return;
        }

        let this = match object {
            Some(object) => self.term_of(object),
            None => Term::This,
        };
        // What the call passes for each parameter, with what it is written as, to name it in the help.
        let mut unreadable: Vec<(Term, String, String)> = Vec::new();
        let mut goals = Vec::new();
        for method in &taken {
            let Some(metadata) = codebase.get_method(method.get_class_name(), method.get_method_name()) else {
                continue;
            };
            let Some(condition) = metadata.condition.as_deref() else {
                continue;
            };
            let passed = passed(metadata, object, arguments);
            let terms: Vec<Term> = passed
                .iter()
                .enumerate()
                .map(|(place, value)| match value {
                    Some(value) => {
                        let term = self.term_of(value);
                        if self.writes(&self.normal(&term)) {
                            let name = metadata.parameters.get(place).map(|parameter| bare(parameter.name.0));
                            unreadable.push((term.clone(), name.unwrap_or_default(), self.source(value_span(value))));
                        }

                        term
                    }
                    None => self.default_of(class, name, place).unwrap_or(Term::Unknown(span.start.offset)),
                })
                .collect();
            goals.push(condition.called_with(&this, &terms));
        }
        if let Some(object) = object
            && self.writes(&self.normal(&this))
        {
            let name = String::from_utf8_lossy(class.as_bytes()).into_owned();
            let name = name.rsplit('\\').next().unwrap_or(&name);
            let name = format!(
                "{}{}",
                name.get(..1).map(str::to_lowercase).unwrap_or_default(),
                name.get(1..).unwrap_or_default()
            );
            unreadable.push((this, name, self.source(value_span(object))));
        }

        let Some(goal) = goals.iter().cloned().reduce(|left, right| binary(b"||", left, right)) else {
            return;
        };
        // Each part of one condition is shown after those before it.
        let parts = if goals.len() == 1 { joined(&goal) } else { vec![goal] };
        let mut known = facts.clone();
        let mut unshown = Vec::new();
        for part in parts {
            if !self.gives(&known, &part) {
                unshown.push(part.clone());
            }
            known.learn(&part, true);
        }
        let Some(unshown) = unshown.into_iter().reduce(|left, right| binary(b"&&", left, right)) else {
            return;
        };

        let call = self.source(span);
        let written = unshown.written(&[]);
        let help = match unreadable.iter().find(|(term, ..)| unshown.holds(&mut |part| part == term)) {
            Some((_, name, source)) => {
                format!("Give {source} a local, test the local, and pass it: const {name} = {source};")
            }
            None => format!("Test it before the call: if ({written}) {{ … }}"),
        };
        self.context.collector.report_with_code(
            IssueCode::UnshownCondition,
            Issue::error(format!("still to show for the call {call}:\n       {written}"))
                .with_annotation(Annotation::primary(span).with_message("Called here."))
                .with_help(help),
        );
    }
}

impl Path<'_, '_, '_> {
    /// Refuses the read or the write of an element of a `List` at `access`, unless `facts` show its index is from 0 to
    /// the size of the `List` less one, spec section 12. A tuple has a type for each index, so a wrong one is refused as a
    /// type, and a `Map` has no index that a size bounds.
    pub(super) fn check_list_index<'arena>(&mut self, access: &ArrayAccess<'arena>, is_write: bool, facts: &Facts)
    where
        Self: TermOf<'arena>,
    {
        let artifacts = self.artifacts;
        let Some(index_type) = artifacts.get_expression_type(access.index) else {
            return;
        };
        // Without the standard library a `List` has no `count`, which the missing library refuses on its own.
        if !self.is_list(access.array)
            || !index_type.is_int()
            || !self.context.codebase.extensions.contains_key(&word(b"count"))
        {
            return;
        }
        if let Some(count) = self.fixed_size(access.array)
            && let Some(index) = index_type.get_single_literal_int_value()
            && usize::try_from(index).is_ok_and(|index| index < count)
        {
            return;
        }

        let array = self.term_of(access.array);
        let index = self.term_of(access.index);
        let size =
            Term::Call { object: Some(Box::new(array.clone())), class: None, name: word(b"count"), arguments: vec![] };
        let below = binary(b"<", index.clone(), size);
        let goal = if matches!(index, Term::Int(value) if value >= 0) {
            below
        } else {
            binary(b"&&", binary(b"<=", Term::Int(0), index), below)
        };
        // A call may give another list each time, so no test of its result shows anything of the next.
        let unreadable = self.writes(&self.normal(&array));
        let mut known = facts.clone();
        let mut unshown = Vec::new();
        for part in joined(&goal) {
            if unreadable || !self.gives(&known, &part) {
                unshown.push(part.clone());
            }
            known.learn(&part, true);
        }
        let Some(unshown) = unshown.into_iter().reduce(|left, right| binary(b"&&", left, right)) else {
            return;
        };

        let written = unshown.written(&[]);
        let call = self.source(access.span());
        let list = self.source(value_span(access.array));
        let help = if is_write {
            format!("Check it before the write: `if ({written}) {{ … }}`, or append with `{list}.add(…)`.")
        } else if unreadable {
            let index = self.source(value_span(access.index));

            format!(
                "Read it with `{list}.getOrNull({index})`, or put `{list}` in a local and check its `count()` first."
            )
        } else {
            let index = self.source(value_span(access.index));

            format!("Read it with `{list}.getOrNull({index})`, or check it first: `if ({written}) {{ … }}`")
        };
        let (kind, place) = if is_write { ("write", "Written here.") } else { ("read", "Read here.") };
        self.context.collector.report_with_code(
            IssueCode::UnshownCondition,
            Issue::error(format!("still to show for the list {kind} {call}:\n       {written}"))
                .with_annotation(Annotation::primary(access.span()).with_message(place))
                .with_help(help),
        );
    }

    /// How many elements `list` holds, where its type says, and nothing that runs can change it: a written list, a
    /// constant local, or a constant of a class.
    pub(super) fn fixed_size(&self, list: &Expression<'_>) -> Option<usize> {
        // A literal of plain elements holds as many as it lists, whatever type its place declares for it.
        if let Expression::Array(array) = list.unparenthesized()
            && array.colon.is_none()
            && array.elements.iter().all(|element| matches!(element, ArrayElement::Value(_)))
        {
            return Some(array.elements.len());
        }
        let fixed = match list.unparenthesized() {
            Expression::Array(_)
            | Expression::LegacyArray(_)
            | Expression::Access(Access::Property(_) | Access::ClassConstant(_)) => true,
            Expression::ConstantAccess(access) => matches!(
                self.context.resolved_names.binding(&access.name),
                Some(Binding::Local(local)) if local.kind == LocalKind::Const
            ),
            _ => false,
        };
        let found = self.artifacts.get_expression_type(list).filter(|_| fixed)?;
        let (Some(TAtomic::Array(TArray::List(known))), 1) = (found.types.first(), found.types.len()) else {
            return None;
        };

        known.known_count.filter(|_| known.element_type.is_never())
    }
}

/// The span of an expression.
fn value_span(expression: &Expression<'_>) -> Span {
    expression.span()
}

/// Reads an expression of the body's arena as a term.
pub(super) trait TermOf<'arena> {
    fn term_of(&mut self, expression: &Expression<'arena>) -> Term;
}

impl<'arena> TermOf<'arena> for Path<'_, '_, 'arena> {
    fn term_of(&mut self, expression: &Expression<'arena>) -> Term {
        self.term(expression)
    }
}
