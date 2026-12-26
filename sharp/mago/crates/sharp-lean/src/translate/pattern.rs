//! What a `match` arm or an `is` tests, as the Lean `match`es, `let`s and conditions that test it, and the choice of
//! branch those tests make.

use mago_codex::ttype::TType;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::union::TUnion;
use mago_span::HasSpan;
use mago_syntax::cst::Hint;
use mago_syntax::cst::ListPattern;
use mago_syntax::cst::ListPatternElement;
use mago_syntax::cst::Pattern;
use mago_syntax::cst::TypePattern;
use mago_word::word;

use crate::issues;
use crate::translate::body::Body;
use crate::translate::body::Branch;
use crate::smt;
use crate::translate::names;

/// Which branch runs, as Lean writes it: `if`s, `match`es that bind a pattern's locals, and `let`s.
#[derive(Clone)]
pub(super) enum Choice {
    Branch(Branch),
    If(String, Box<Choice>, Box<Choice>),
    /// The term matched, and each pattern with its branch.
    Match(String, Vec<(String, Choice)>),
    Let(String, String, Box<Choice>),
}

/// What a `match` arm or an `is` tests, as Lean tests it: the Lean patterns its subject and parts of the subject match,
/// outermost first, the locals it binds from them, and the conditions it adds.
#[derive(Default)]
pub(super) struct Test {
    /// Each term and the pattern it matches, as [`smt::is`] reads it.
    matches: Vec<(String, String)>,
    pub(super) lets: Vec<(String, String)>,
    pub(super) conditions: Vec<String>,
}

impl Test {
    /// The test that `subject`, of a type that takes `null` when `nullable`, is a value of the case whose pattern is
    /// `case`, whatever fields the case holds.
    pub(super) fn case(subject: &str, case: String, nullable: bool) -> Test {
        let pattern = if nullable { format!("some ({case})") } else { case };

        Test { matches: vec![(subject.to_owned(), pattern)], ..Test::default() }
    }

    /// The test of a pattern that names no value as one condition: each of its matches and each of its conditions.
    pub(super) fn condition(self) -> String {
        assert!(self.lets.is_empty(), "a pattern that names no value binds no local");

        self.guard()
    }

    /// Whether the test holds. A condition reads the names the test binds, so it stands inside them.
    fn guard(&self) -> String {
        let mut parts: Vec<String> = self.matches.iter().map(|(term, pattern)| smt::is(term, pattern)).collect();
        if !self.conditions.is_empty() {
            parts.push(self.lets.iter().rev().fold(smt::all(&self.conditions), |term, (name, value)| {
                format!("(let (({name} {value})) {term})")
            }));
        }

        smt::all(&parts)
    }
}

impl Body<'_, '_> {
    /// What `subject`, a term of `r#type`, matching `pattern` tests, or `None` after recording why Lean cannot test
    /// it. With `written`, the subject as PHP# writes it, a list pattern names each element before its rest that it
    /// leaves unnamed by its place, so a goal of a law's case reads `lines[0]` where the arm `[Line, ...rest]` names
    /// none.
    pub(super) fn test(
        &mut self,
        subject: &str,
        written: Option<&str>,
        r#type: &TUnion,
        pattern: &Pattern,
    ) -> Option<Test> {
        match pattern {
            Pattern::Type(pattern) => self.type_test(subject, r#type, pattern),
            Pattern::List(list) => self.list_test(subject, written, r#type, list),
            Pattern::Parenthesized(parenthesized) => self.test(subject, written, r#type, parenthesized.pattern),
            Pattern::Value(_) if let Some(test) = self.case_test(subject, r#type, pattern) => Some(test),
            _ => {
                let condition = self.pattern(subject, r#type, pattern)?;

                Some(Test { conditions: vec![condition], ..Test::default() })
            }
        }
    }

    /// A type pattern holds for a value of the type it names, a case's for a value of that case, whose fields match the
    /// patterns the case's pattern gives them, and an implementer's of a sealed interface for the interface's value its
    /// constructor holds, or a case of an enum that implements it. A value of a union of one enum's cases is a value of
    /// the enum, spec section 20.2. Lean knows nothing else about a value's type while the code runs.
    fn type_test(&mut self, subject: &str, r#type: &TUnion, pattern: &TypePattern) -> Option<Test> {
        let atomics: Vec<&TAtomic> = r#type.types.iter().filter(|atomic| !atomic.is_null()).collect();
        let joined = self.joined_enum(r#type).map(|r#enum| TAtomic::Object(TObject::new_named(word(r#enum))));
        let atomic = match (&joined, atomics.as_slice()) {
            (Some(r#enum), _) => r#enum,
            (None, [atomic]) => *atomic,
            (None, _) => {
                self.unmodeled(pattern.span(), "a type test".to_owned(), issues::TYPE_TEST);
                return None;
            }
        };

        let name = pattern.variable.map(|variable| names::identifier(variable.value));
        let held = if r#type.is_nullable() { format!("(val {subject})") } else { subject.to_owned() };
        let mut parts = Test::default();
        let (tested, value) = if pattern.properties.is_some() {
            return self.untested(pattern, atomic);
        } else if pattern.fields.is_none() && self.names_type(&pattern.hint, atomic) {
            (None, held)
        } else if pattern.fields.is_none()
            && let Some((_, constructor)) = self.implementer(&pattern.hint, atomic)
        {
            let value = format!("({constructor}.value {held})");
            (Some(format!("({constructor} _)")), value)
        } else if let Some((interface, case)) = self.case(&pattern.hint, atomic) {
            let value = match &interface {
                Some(constructor) => format!("({constructor}.value {held})"),
                None => held,
            };
            self.fields(pattern, &case, &value, &mut parts)?;
            let tested = format!("({case} ..)");
            let tested = match interface {
                Some(constructor) => format!("({constructor} {tested})"),
                None => tested,
            };
            (Some(tested), value)
        } else {
            return self.untested(pattern, atomic);
        };

        let mut test = Test::default();
        if r#type.is_nullable() {
            let tested = tested.unwrap_or_else(|| "_".to_owned());
            test.matches.push((subject.to_owned(), format!("some ({tested})")));
        } else {
            test.matches.extend(tested.map(|tested| (subject.to_owned(), tested)));
        }
        test.lets.extend(name.map(|name| (name, value)));
        test.matches.extend(parts.matches);
        test.lets.extend(parts.lets);
        test.conditions.extend(parts.conditions);

        Some(test)
    }

    /// The test of each field the case `pattern` names, of the case `case` that `value` is, as [`Self::bound`] gives
    /// it, which `parts` takes.
    fn fields(&mut self, pattern: &TypePattern, case: &str, value: &str, parts: &mut Test) -> Option<()> {
        let (Some(fields), Hint::Identifier(identifier)) = (pattern.fields, &pattern.hint) else {
            return Some(());
        };
        let parameters = self.checked.types().constructor_parameters(word(self.checked.names().get(identifier)));
        for (field, parameter) in fields.fields.iter().zip(parameters) {
            let Some(field_type) = parameter.get_type_metadata().map(|metadata| &metadata.type_union) else {
                unreachable!("a field of a case has a type, at {:?}", field.span());
            };
            let name = parameter.get_name().0.as_bytes();
            let name = name.strip_prefix(b"$").unwrap_or(name);
            self.bound(field_type, field, &format!("({} {value})", names::member(case, name)), parts)?;
        }

        Some(())
    }

    /// Records why Lean cannot test `pattern` on a value of `atomic`: an interface that is not sealed has implementers
    /// a law cannot list, and any other test reads types while the code runs.
    fn untested(&mut self, pattern: &TypePattern, atomic: &TAtomic) -> Option<Test> {
        if let Some(interface) = self.open_interface(atomic) {
            let reason = issues::open_interface(&interface);
            self.unmodeled(pattern.span(), format!("a type test of the interface {interface}"), reason);
        } else {
            self.unmodeled(pattern.span(), "a type test".to_owned(), issues::TYPE_TEST);
        }

        None
    }

    /// A list pattern holds for a list that has its leading elements, then, after a rest, its last ones. The rest is
    /// what comes between them.
    fn list_test(&mut self, subject: &str, written: Option<&str>, r#type: &TUnion, list: &ListPattern) -> Option<Test> {
        let atomics: Vec<&TAtomic> = r#type.types.iter().filter(|atomic| !atomic.is_null()).collect();
        let [TAtomic::Array(TArray::List(list_type))] = atomics.as_slice() else {
            self.unmodeled(list.span(), "a list pattern on a value that is no List".to_owned(), issues::TYPE_TEST);
            return None;
        };
        let element = &list_type.element_type;
        let rest = list.elements.iter().position(|element| matches!(element, ListPatternElement::Rest(_)));
        let (before, after) = match rest {
            Some(rest) => (&list.elements.as_slice()[..rest], &list.elements.as_slice()[rest + 1..]),
            None => (list.elements.as_slice(), &[][..]),
        };
        let rest = rest.and_then(|rest| match &list.elements.as_slice()[rest] {
            ListPatternElement::Rest(rest) => Some(rest),
            ListPatternElement::Pattern(_) => None,
        });

        let mut test = Test::default();
        let mut held = subject.to_owned();
        if r#type.is_nullable() {
            test.matches.push((subject.to_owned(), "some (_)".to_owned()));
            held = format!("(val {subject})");
        }

        let mut parts = Test::default();
        let length = format!("(seq.len {held})");
        let count = before.len() + after.len();
        parts.conditions.push(if list.elements.len() == count {
            format!("(= {length} {count})")
        } else {
            format!("(>= {length} {count})")
        });
        for (place, pattern) in before.iter().enumerate() {
            let term = format!("(seq.nth {held} {place})");
            if let Some(written) = written {
                parts.lets.push((format!("«{written}[{place}]»"), term.clone()));
            }
            self.element(element, pattern, &term, &mut parts)?;
        }
        for (place, pattern) in after.iter().enumerate() {
            let term = format!("(seq.nth {held} (- {length} {}))", after.len() - place);
            self.element(element, pattern, &term, &mut parts)?;
        }
        if let Some(name) = rest.and_then(|rest| rest.variable.map(|variable| names::identifier(variable.value))) {
            parts.lets.push((name, format!("(seq.extract {held} {} (- {length} {count}))", before.len())));
        }
        test.matches.extend(parts.matches);
        test.lets.extend(parts.lets);
        test.conditions.extend(parts.conditions);

        Some(test)
    }

    /// The test of one element of a list pattern, whose elements are of `r#type`, of the element `term`, as
    /// [`Self::bound`] gives it.
    fn element(
        &mut self,
        r#type: &TUnion,
        pattern: &ListPatternElement,
        term: &str,
        parts: &mut Test,
    ) -> Option<()> {
        let ListPatternElement::Pattern(pattern) = pattern else {
            unreachable!("a list pattern has at most one rest");
        };

        self.bound(r#type, pattern, term, parts)
    }

    /// The test of a part of a value, `term`, of `r#type`, which `pattern` tests: `parts` takes the name it binds, when
    /// it holds for every value of the type, and else its whole test.
    fn bound(&mut self, r#type: &TUnion, pattern: &Pattern, term: &str, parts: &mut Test) -> Option<()> {
        if let Pattern::Type(TypePattern { hint, fields: None, properties: None, variable }) = pattern
            && !r#type.is_nullable()
            && let [atomic] = r#type.types.as_ref()
            && self.names_type(hint, atomic)
        {
            parts.lets.extend(variable.map(|variable| (names::identifier(variable.value), term.to_owned())));
            return Some(());
        }

        let test = self.test(term, None, r#type, pattern)?;
        parts.matches.extend(test.matches);
        parts.lets.extend(test.lets);
        parts.conditions.extend(test.conditions);

        Some(())
    }
}

/// Which branch runs: the first arm whose test holds, else `otherwise`.
pub(super) fn choice(arms: Vec<(Test, Branch)>, otherwise: Branch) -> Choice {
    let mut next = Choice::Branch(otherwise);
    for (test, branch) in arms.into_iter().rev() {
        let guard = test.guard();
        let mut inner = Choice::Branch(branch);
        for (name, value) in test.lets.into_iter().rev() {
            inner = Choice::Let(name, value, Box::new(inner));
        }
        next = if guard == "true" { inner } else { Choice::If(guard, Box::new(inner), Box::new(next)) };
    }

    next
}
