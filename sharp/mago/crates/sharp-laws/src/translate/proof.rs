//! A law's proof as the questions the solver is asked: one for each case of its body, or one of its claim for a law
//! without one.
//!
//! Each `if` is a case split on its condition and each `match` arm a case of its subject, and each call of a law is a
//! fact of the cases after it, once its `when` condition is a question of its own. A call of the law itself on a smaller
//! value is the induction's hypothesis.

use mago_analyzer::smaller::Path;
use mago_analyzer::smaller::Step;
use mago_database::file::FileId;
use mago_names::binding::Binding;
use mago_sharp_bridge::CheckedProgram;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Block;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Law as LawNode;
use mago_syntax::cst::LawProof;
use mago_syntax::cst::Pattern;
use mago_syntax::cst::PatternMatch;
use mago_syntax::cst::PatternMatchArm;
use mago_syntax::cst::PatternMatchArmBody;
use mago_syntax::cst::Statement;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_word::Word;
use mago_word::word;

use crate::issues;
use crate::reach::Reach;
use crate::smt;
use crate::translate::Unmodeled;
use crate::translate::Use;
use crate::translate::body::Body;
use crate::translate::names;

/// The questions a law asks, and what its errors name.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Proof {
    /// Whether the law has no body, so the checker proves it alone.
    pub(crate) alone: bool,
    /// The question of each of its cases, in their order: the names it declares, and one claim that no values may hold.
    pub(crate) closes: Vec<String>,
    /// For a law whose cases are its parameters' cases, the one question of the law unsplit, asked first: it proves
    /// every case at once, and the cases are asked where it does not, to name the one that fails.
    #[serde(default)]
    pub(crate) whole: Option<String>,
    /// The law's claim as PHP# writes it, which a case's goal prints as when it holds a part PHP# writes no other way.
    pub(crate) claim: String,
    /// Each case the proof closes, in the order of its index, from 1.
    pub(crate) cases: Vec<Case>,
    /// Each call of a law in the body, in the order of its index, from 1.
    pub(crate) calls: Vec<LawCall>,
    /// Each question that asks a call's `when`, by its place in `closes`, with the call's place in `calls`.
    #[serde(default)]
    pub(crate) asked_calls: Vec<(usize, usize)>,
    /// The statement of each law the body calls, the law itself apart, with where it is first called and the file that
    /// states it, when the analysis knows it.
    pub(crate) laws: Vec<(String, Span, Option<FileId>)>,
    pub(crate) uses: Vec<Use>,
    pub(crate) unmodeled: Vec<Unmodeled>,
    /// For an invariant of a machine, spec section 20.2, the entry point or move each case proves it after, in the
    /// order of the case's index, as written: `pay(cents)`. The trace search reports as the case after them. Empty for
    /// any other law.
    pub(crate) after: Vec<String>,
    /// For a machine's invariant, the case of each value the entry point or move of each part takes, as PHP# writes
    /// it: `status is Run.Open`.
    pub(crate) splits: Vec<Vec<String>>,
    /// For a machine's invariant, the questions for a run of entry points and moves that breaks it, one for each length,
    /// shortest first.
    pub(crate) traces: Vec<String>,
    /// Each entry point and move a run takes, by the number a trace picks it by, with its parameters' names.
    pub(crate) steps: Vec<(String, Vec<String>)>,
}

/// Each of `scopes` once for each of `cases`, a case of the value `held` of the parameter `name`, by its constructor,
/// with how PHP# writes what holds of it.
fn split<'prover, 'program, 'ast, 'arena>(
    scopes: &[Scope<'prover, 'program, 'ast, 'arena>],
    held: &str,
    name: &str,
    cases: &[(String, String)],
) -> Vec<Scope<'prover, 'program, 'ast, 'arena>> {
    scopes
        .iter()
        .flat_map(|scope| {
            cases.iter().map(|(constructor, written)| {
                let mut case = scope.clone();
                case.known.push(Known::Holds(format!("((_ is {constructor}) {held})")));
                case.hypotheses.push(format!("{name} {written}"));
                case
            })
        })
        .collect()
}

/// The text `span` covers: in the file, or in the text of a law a type owes, which the parser read past the file's end.
/// A span of neither is a bug, which fails in a debug build.
fn written(checked: &CheckedProgram<'_>, span: Span) -> String {
    let (start, end) = (span.start.offset as usize, span.end.offset as usize);
    let text = checked.file().contents().get(start..end).or_else(|| checked.program().owed_text(span));
    debug_assert!(text.is_some(), "no text holds the span {start}..{end}");

    text.map_or_else(String::new, |text| String::from_utf8_lossy(text).into_owned())
}

impl Proof {
    /// The proof of `statement`, a claim that takes no value.
    pub(crate) fn closed(statement: &str, checked: &CheckedProgram<'_>, claim: &Expression<'_>) -> Proof {
        Proof {
            alone: true,
            closes: vec![format!("(assert (not {statement}))")],
            claim: written(checked, claim.span()),
            cases: vec![Case::default()],
            ..Proof::default()
        }
    }
}

/// A law of an interface that a law over the interface's values takes as a fact, spec section 28: each PHP# implementer
/// proves it, so the law's statement assumes it.
#[derive(Debug, Clone)]
pub(crate) struct Fact {
    /// The interface law's statement.
    pub(crate) statement: String,
    /// The premise the law's statement states.
    pub(crate) premise: String,
    /// The file that states the interface law, when the analysis knows it.
    pub(crate) file: Option<FileId>,
    /// As messages name it: `Ledger.creditAdds`.
    pub(crate) place: String,
}

/// One case of a law's proof: the end of the body, or a `return;`, on one path through its conditions.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Case {
    /// What holds in the case, in PHP#: the law's `when` condition, then each condition and pattern on the way.
    pub(crate) conditions: Vec<String>,
    /// The call of the law itself on a smaller value the case knows of, when it makes none.
    pub(crate) smaller: Option<(String, String)>,
}

/// A call of a law in a body, whose `when` condition, when the law has one, the case it is in must show.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct LawCall {
    pub(crate) span: Span,
    /// As written: `neverAbovePaid(p, r)`.
    pub(crate) written: String,
    /// What holds where the call is, in PHP#, as a case's conditions.
    pub(crate) conditions: Vec<String>,
}

/// What a case of a law knows: a condition, or a name's value.
#[derive(Clone)]
enum Known {
    Holds(String),
    Let(String, String),
}

/// What holds on one path through a body.
#[derive(Clone)]
struct Scope<'prover, 'program, 'ast, 'arena> {
    known: Vec<Known>,
    locals: Vec<&'ast Statement<'arena>>,
    /// Each condition the path holds, in PHP#.
    hypotheses: Vec<String>,
    /// What the conditions and patterns on the path show about the law's parameters.
    path: Path<'prover, 'program>,
    /// Whether the path calls the law itself.
    recurses: bool,
}

/// What writes the proof of one law.
pub(crate) struct Prover<'prover, 'program, 'ast, 'arena> {
    goal: String,
    constants: Vec<String>,
    checked: &'prover CheckedProgram<'program>,
    reach: &'prover Reach,
    /// The fully qualified PHP name of the class-like that states the law.
    full: Word,
    /// The law as messages name it: `Money.timesKeepsCurrency`.
    place: String,
    law: &'ast LawNode<'arena>,
    statement: String,
    proof: Proof,
    /// The parameter the body's first call of the law itself makes smaller, and how, which every other call of it makes
    /// smaller too, so the induction ends.
    step: Option<(usize, Step)>,
    /// The interface laws the statement assumes, in its order.
    assumed: Vec<Fact>,
    /// The interface whose values the proof reads as one implementer's, and the implementer, as [`Body::reads_as`] says.
    reading: Option<(Word, Word)>,
}

impl<'prover, 'program, 'ast, 'arena> Prover<'prover, 'program, 'ast, 'arena> {
    pub(crate) fn new(
        checked: &'prover CheckedProgram<'program>,
        reach: &'prover Reach,
        full: Word,
        place: String,
        law: &'ast LawNode<'arena>,
        statement: String,
    ) -> Self {
        Self {
            checked,
            reach,
            full,
            place,
            law,
            statement,
            proof: Proof::default(),
            step: None,
            assumed: Vec::new(),
            reading: None,
            goal: String::new(),
            constants: Vec::new(),
        }
    }

    /// Proves the law from the interface laws `facts` its statement assumes.
    pub(crate) fn assuming(mut self, facts: Vec<Fact>) -> Self {
        self.assumed = facts;
        self
    }

    /// Proves the law with each value of `interface` read as one of `implementer`, as [`Body::reads_as`] says.
    pub(crate) fn reading(mut self, interface: Word, implementer: Word) -> Self {
        self.reading = Some((interface, implementer));
        self
    }

    /// A translation of the law's code on the path `scope`, whose calls of the law's class pass the smaller values
    /// the path shows.
    fn body(&self, scope: &Scope<'prover, 'program, 'ast, 'arena>) -> Body<'prover, 'program> {
        let mut body = Body::for_law(self.checked, self.reach, self.full, self.place.clone(), self.law);
        body.on_path(scope.path.clone());
        if let Some((interface, implementer)) = self.reading {
            body.reads_as(interface, implementer);
        }

        body
    }

    /// The questions of the law over `binders`, the names `parameters`, with `preconditions`, that each value the law
    /// takes keeps its class-like's precondition, as facts of each.
    pub(crate) fn prove(mut self, binders: &[String], parameters: &[String], preconditions: &[String]) -> Proof {
        let goal = std::iter::once(self.statement.clone()).chain(parameters.iter().cloned()).collect::<Vec<_>>();
        self.goal = format!("(not {})", smt::apply(&goal));
        self.constants = binders.iter().map(|binder| format!("(declare-const {}", &binder[1..])).collect();
        self.constants.extend(preconditions.iter().map(|held| format!("(assert {held})")));
        let mut scope = Scope {
            known: Vec::new(),
            locals: Vec::new(),
            hypotheses: Vec::new(),
            path: Path::new(self.checked.names(), self.law.parameter_list.parameters.iter()),
            recurses: false,
        };
        if let Some(condition) = &self.law.condition {
            scope.hypotheses.push(self.source(condition.expression.span()));
        }
        match &self.law.proof {
            LawProof::Checker(_) => {
                let cases = self.case_scopes(&scope, parameters);
                if cases.len() > 1 {
                    self.ask(&scope, self.goal.clone());
                    self.proof.whole = self.proof.closes.pop();
                }
                for case in cases {
                    self.close(&case);
                }
            }
            LawProof::Body(body) => {
                // Each question of the body knows the law's `when`, as the statement defines it.
                if self.law.condition.is_some() {
                    let when = std::iter::once(names::member(&self.statement, b"$when"))
                        .chain(parameters.iter().cloned())
                        .collect::<Vec<_>>();
                    scope.known.push(Known::Holds(smt::apply(&when)));
                }
                let statements: Vec<&Statement> = body.statements.iter().collect();
                self.statements(&statements, scope);
            }
        }

        self.proof.alone = matches!(self.law.proof, LawProof::Checker(_));
        self.proof.claim = self.source(self.law.claim.span());
        self.proof
    }

    /// The questions of `statements`, the rest of a path through the body, which `scope` holds on.
    fn statements(
        &mut self,
        statements: &[&'ast Statement<'arena>],
        mut scope: Scope<'prover, 'program, 'ast, 'arena>,
    ) {
        let Some((statement, rest)) = statements.split_first() else {
            self.close(&scope);
            return;
        };

        match statement {
            Statement::Return(_) => self.close(&scope),
            Statement::Block(block) => {
                let inner: Vec<&Statement> = block.statements.iter().chain(rest.iter().copied()).collect();
                self.statements(&inner, scope);
            }
            Statement::LocalDeclaration(_) => {
                scope.locals.push(statement);
                self.statements(rest, scope);
            }
            Statement::If(r#if) => {
                let mut translation = self.body(&scope);
                let branches = translation.branches(r#if);
                self.proof.unmodeled.extend(translation.finish().2);
                let Some(branches) = branches else {
                    return;
                };
                let condition = self.condition(&scope, branches.condition);
                let written = self.source(branches.condition.span());

                let mut then = scope.clone();
                then.known.push(Known::Holds(condition.clone()));
                then.hypotheses.push(written);
                then.path = scope.path.branch(branches.condition, true);
                let branch: Vec<&Statement> = std::iter::once(branches.then).chain(rest.iter().copied()).collect();
                self.statements(&branch, then);

                let mut otherwise = scope;
                otherwise.known.push(Known::Holds(format!("(not {condition})")));
                otherwise.hypotheses.push(negated(self, branches.condition));
                otherwise.path = otherwise.path.branch(branches.condition, false);
                let branch: Vec<&Statement> = branches.otherwise.into_iter().chain(rest.iter().copied()).collect();
                self.statements(&branch, otherwise);
            }
            Statement::PatternMatch(r#match) => self.r#match(r#match, rest, scope),
            Statement::Expression(expression) => {
                if let Expression::Call(call) = expression.expression {
                    self.call(call, &mut scope);
                }
                self.statements(rest, scope);
            }
            _ => self.statements(rest, scope),
        }
    }

    /// A `match` statement: each arm is a case that knows its pattern and its `when` guard, as the pattern tests of a
    /// method's `match` test them, and `default` is the case where no arm matches. An arm that joins patterns with `or`
    /// is a case for each of them, as the arms written one per pattern are, so an error names the pattern it fails for.
    fn r#match(
        &mut self,
        r#match: &'ast PatternMatch<'arena>,
        rest: &[&'ast Statement<'arena>],
        scope: Scope<'prover, 'program, 'ast, 'arena>,
    ) {
        let mut body = self.body(&scope);
        let (computed, subject) = body.nested(|body| body.value(r#match.expression));
        if !computed.is_empty() || !self.names_value(&scope, r#match.expression) {
            self.proof.unmodeled.push(Unmodeled {
                span: r#match.expression.span(),
                what: format!("a match on `{}`", self.source(r#match.expression.span())),
                place: self.place.clone(),
                reason: issues::LAW_MATCH.into(),
            });
            return;
        }

        let r#type = self.checked.types().expression_type(r#match.expression);
        let written = self.source(r#match.expression.span());
        let statements = |block: Option<&'ast Block<'arena>>| -> Vec<&'ast Statement<'arena>> {
            block.into_iter().flat_map(|block| block.statements.iter()).chain(rest.iter().copied()).collect()
        };
        let (paths, missed_path) = scope.path.arms(r#match.expression, r#match.arms.as_slice());
        // What holds where no arm before matched: each arm's pattern failed, or its guard did.
        let mut missed = Vec::new();
        let mut default = None;
        let mut before: Vec<Known> = Vec::new();
        let mut tested = true;
        'arms: for (arm, path) in r#match.arms.iter().zip(paths) {
            let PatternMatchArmBody::Block(block) = arm.body() else {
                continue;
            };
            let PatternMatchArm::Pattern(arm) = arm else {
                default = Some(block);
                continue;
            };
            for pattern in joined(arm.pattern) {
                let Some(mut test) = body.test(&subject, Some(&written), r#type, pattern) else {
                    tested = false;
                    break 'arms;
                };
                let pattern = self.source(pattern.span());
                let (holds, fails_here) = match &arm.guard {
                    Some(guard) => {
                        let Some(condition) = body.pure(guard.condition, "a guard that can throw", issues::GUARD)
                        else {
                            tested = false;
                            break 'arms;
                        };
                        // The guard reads what the pattern binds, so it is asked where those names are bound.
                        let bound = test
                            .lets
                            .iter()
                            .rev()
                            .fold(condition, |body, (name, value)| format!("(let (({name} {value})) {body})"));
                        test.conditions.push(bound);
                        let guarded = format!("{written} is {pattern} && {}", self.source(guard.condition.span()));
                        (guarded.clone(), format!("!({guarded})"))
                    }
                    None => (format!("{written} is {pattern}"), format!("{written} is not {pattern}")),
                };

                let mut case = scope.clone();
                case.known.extend(before.iter().cloned());
                let matched = format!("(and true {})", test.conditions.join(" "));
                case.known.push(Known::Holds(matched.clone()));
                case.known.extend(test.lets.iter().map(|(name, value)| Known::Let(name.clone(), value.clone())));
                before.push(Known::Holds(format!("(not {matched})")));
                case.hypotheses.push(holds);
                case.path = path.clone();
                self.statements(&statements(Some(block)), case);

                missed.push(fails_here);
            }
        }
        self.proof.uses.append(&mut body.uses);
        self.proof.unmodeled.append(&mut body.unmodeled);
        if !tested {
            return;
        }

        let mut otherwise = scope;
        otherwise.known.extend(before);
        if !missed.is_empty() {
            otherwise.hypotheses.push(missed.join(" && "));
        }
        otherwise.path = missed_path;
        self.statements(&statements(default), otherwise);
    }

    /// A call statement of a law: a question that the called law's `when` condition holds of the arguments, and its
    /// claim of them, a fact of each question after it. Arguments that compute are bound to `«$argN»` in both.
    fn call(&mut self, call: &'ast Call<'arena>, scope: &mut Scope<'prover, 'program, 'ast, 'arena>) {
        let Some((key, file, arguments)) = self.called(call) else {
            return;
        };
        // A law of an interface the statement assumes is a fact of each question already.
        let assumed = self.assumed.iter().find(|fact| fact.statement == key).cloned();
        if let Some(fact) = &assumed {
            self.proof.uses.push(Use {
                key: key.clone(),
                file: fact.file,
                place: fact.place.clone(),
                smaller: None,
                names_only: false,
            });
        }
        if key == self.statement {
            scope.recurses = true;
            let step = self
                .body(scope)
                .smaller(call.get_argument_list())
                .filter(|(smaller, _)| smaller.parameter == smaller.argument)
                .map(|(smaller, _)| (smaller.parameter, smaller.step));
            // The analysis refuses such a call, and an induction that does not end would prove anything.
            if step.is_none_or(|step| *self.step.get_or_insert(step) != step) {
                self.proof.unmodeled.push(Unmodeled {
                    span: call.span(),
                    what: "a law calls itself only on a smaller value".to_owned(),
                    place: self.place.clone(),
                    reason: issues::LAW_MATCH.into(),
                });
            }
        } else if assumed.is_none() && !self.proof.laws.iter().any(|(law, ..)| *law == key) {
            self.proof.laws.push((key.clone(), call.span(), file));
        }

        let values: Vec<&Expression> = arguments.iter().map(Argument::value).collect();
        let (computed, terms, uses, unmodeled) = self.body(scope).terms(&scope.locals, &values);
        self.proof.uses.extend(uses);
        self.proof.unmodeled.extend(unmodeled);
        self.proof.calls.push(LawCall {
            span: call.span(),
            written: self.source(call.span()),
            conditions: scope.hypotheses.clone(),
        });
        let place = self.proof.calls.len() - 1;
        let mut block = computed;
        let applied = if block.is_empty() {
            terms
        } else {
            let names: Vec<String> = (1..=terms.len()).map(|at| format!("«$arg{at}»")).collect();
            block.extend(names.iter().zip(&terms).map(|(name, term)| smt::r#let(name, term)));
            names
        };
        // `name` of the arguments, which holds where they compute to a value.
        let holds = |name: String| {
            let called = smt::apply(&std::iter::once(name).chain(applied.iter().cloned()).collect::<Vec<_>>());
            if block.is_empty() {
                return called;
            }

            smt::holds(&smt::fold(&[block.as_slice(), &[smt::ret(&called)]].concat(), "Bool"), true)
        };
        let (needed, fact) = (holds(names::member(&key, b"$when")), holds(key));
        self.ask(scope, format!("(not {needed})"));
        self.proof.asked_calls.push((self.proof.closes.len() - 1, place));
        scope.known.push(Known::Holds(fact));
    }

    /// The statement of the law `call` calls, `Class.law(…)` a law of `Class`, the file that declares `Class`, when the
    /// analysis knows it, and the call's arguments.
    fn called(&self, call: &'ast Call<'arena>) -> Option<(String, Option<FileId>, &'ast [Argument<'arena>])> {
        let Call::Method(call) = call else {
            return None;
        };
        let class = self.checked.names().static_call_class(call)?;
        let ClassLikeMemberSelector::Identifier(name) = &call.method else {
            return None;
        };
        let full = word(self.checked.names().get(&class.name));
        let file = self.reach.class(full).map(|reached| reached.file);

        Some((
            names::member(&names::full_name(full.as_bytes()), name.value),
            file,
            call.argument_list.arguments.as_slice(),
        ))
    }

    /// That the condition `expression` computes to `true`.
    fn condition(
        &mut self,
        scope: &Scope<'prover, 'program, 'ast, 'arena>,
        expression: &'ast Expression<'arena>,
    ) -> String {
        let (lines, terms, uses, unmodeled) = self.body(scope).terms(&scope.locals, &[expression]);
        self.proof.uses.extend(uses);
        self.proof.unmodeled.extend(unmodeled);
        let mut lines = lines;
        lines.push(smt::ret(&terms[0]));

        smt::holds(&smt::fold(&lines, "Bool"), false)
    }

    /// Asks `question`, which no values may hold, where all that the path `scope` knows does.
    fn ask(&mut self, scope: &Scope<'prover, 'program, 'ast, 'arena>, mut question: String) {
        for known in scope.known.iter().rev() {
            question = match known {
                Known::Holds(condition) => format!("(and {condition} {question})"),
                Known::Let(name, value) => format!("(let (({name} {value})) {question})"),
            };
        }
        self.proof.closes.push(format!("{}\n(assert {question})", self.constants.join("\n")));
    }

    /// Asks the claim of the case the path `scope` ends in.
    fn close(&mut self, scope: &Scope<'prover, 'program, 'ast, 'arena>) {
        let smaller = (!scope.recurses).then(|| self.smaller_call(scope)).flatten();
        self.proof.cases.push(Case { conditions: scope.hypotheses.clone(), smaller });
        self.ask(scope, self.goal.clone());
    }

    /// The call of the law itself on the first smaller value the path `scope` shows, a list pattern's rest before an
    /// int one step towards its bound, and the parameter it makes smaller.
    fn smaller_call(&self, scope: &Scope<'prover, 'program, 'ast, 'arena>) -> Option<(String, String)> {
        let rest = scope.path.rests.first().map(|(rest, parameter)| (*parameter, self.source(*rest)));
        let (place, value) = rest.or_else(|| {
            let fact = scope.path.facts.first()?;
            let operator = match fact.step {
                Step::Down(_) => "-",
                Step::Up(_) => "+",
                Step::Rest => return None,
            };
            Some((fact.parameter, format!("{} {operator} 1", self.parameter_written(fact.parameter))))
        })?;
        let arguments: Vec<String> = (0..self.law.parameter_list.parameters.len())
            .map(|index| if index == place { value.clone() } else { self.parameter_written(index) })
            .collect();

        Some((self.parameter_written(place), format!("{}({})", self.place, arguments.join(", "))))
    }

    /// `scope` once for each way the values the law takes are a case each of their enum or sealed interface, so each
    /// case a law fails for is reported on its own, with `retry is Retry.ExponentialRamp` among its conditions.
    fn case_scopes(
        &self,
        scope: &Scope<'prover, 'program, 'ast, 'arena>,
        parameters: &[String],
    ) -> Vec<Scope<'prover, 'program, 'ast, 'arena>> {
        let mut scopes = vec![scope.clone()];
        let resolved = self.checked.names();
        for (parameter, held) in self.law.parameter_list.parameters.iter().zip(parameters) {
            let name = parameter.variable.name.strip_prefix(b"$").unwrap_or(parameter.variable.name);
            let name = String::from_utf8_lossy(name);
            let Some(Hint::Identifier(identifier)) = &parameter.hint else {
                continue;
            };
            if resolved.is_type_parameter(identifier) {
                continue;
            }
            let class = word(resolved.get(identifier));
            let symbol = names::full_name(class.as_bytes());
            let short = names::short_name(class.as_bytes());
            // Each case by its constructor, with how PHP# names it.
            let cases: Vec<(String, String)> = match self.reach.implementers(class) {
                Some(implementers) => implementers
                    .iter()
                    .map(|implementer| {
                        let case = names::short_name(implementer.as_bytes());
                        (names::member(&symbol, case.as_bytes()), format!("is {case}"))
                    })
                    .collect(),
                None => self
                    .reach
                    .cases(class)
                    .iter()
                    .map(|case| {
                        let written = format!("is {short}.{}", String::from_utf8_lossy(case.as_bytes()));
                        (names::member(&symbol, case.as_bytes()), written)
                    })
                    .collect(),
            };
            // A value of one case needs no split, and a value of a case's own class is that case already.
            let bytes = class.as_bytes();
            let one_case = bytes.iter().rposition(|&byte| byte == b'\\').is_some_and(|at| {
                let (r#enum, case) = (word(&bytes[..at]), word(&bytes[at + 1..]));

                self.checked.types().enum_case_class(r#enum, case).is_some()
            });
            if one_case || cases.len() < 2 {
                continue;
            }
            scopes = split(&scopes, held, &name, &cases);
        }

        scopes
    }

    fn parameter_written(&self, place: usize) -> String {
        let parameter = &self.law.parameter_list.parameters.as_slice()[place];

        String::from_utf8_lossy(parameter.variable.name.strip_prefix(b"$").unwrap_or(parameter.variable.name))
            .into_owned()
    }

    /// Whether `expression` names a value the proof names: a parameter of the law, a value a pattern of its
    /// body names, or a property of one. A local of the body is none of them, since only the code that computes a law
    /// call's arguments declares it.
    fn names_value(&self, scope: &Scope<'prover, 'program, 'ast, 'arena>, expression: &Expression) -> bool {
        match expression {
            Expression::Parenthesized(parenthesized) => self.names_value(scope, parenthesized.expression),
            Expression::Access(Access::Property(access)) => self.names_value(scope, access.object),
            Expression::ConstantAccess(name) => match self.checked.names().binding(&name.name) {
                Some(Binding::Local(local)) => !scope.locals.iter().any(|statement| {
                    let Statement::LocalDeclaration(declaration) = statement else {
                        return false;
                    };
                    declaration
                        .target
                        .names()
                        .iter()
                        .any(|name| name.span.start.offset == local.declaration.start.offset)
                }),
                _ => false,
            },
            _ => false,
        }
    }

    fn source(&self, span: Span) -> String {
        written(self.checked, span)
    }
}

/// The patterns `pattern` joins with `or`, in their order, or `pattern` alone when it joins none. No pattern under `or`
/// declares a variable, so each one tests the subject alone.
fn joined<'ast, 'arena>(pattern: &'ast Pattern<'arena>) -> Vec<&'ast Pattern<'arena>> {
    match pattern {
        Pattern::Binary(binary) if !binary.is_and() => {
            let mut patterns = joined(binary.left);
            patterns.extend(joined(binary.right));
            patterns
        }
        Pattern::Parenthesized(parenthesized) => joined(parenthesized.pattern),
        _ => vec![pattern],
    }
}

/// `condition`'s negation as PHP# writes it: a comparison flipped, a `!` removed, or `!(…)` around anything else.
fn negated(prover: &Prover, condition: &Expression) -> String {
    match condition {
        Expression::Parenthesized(parenthesized) => negated(prover, parenthesized.expression),
        Expression::UnaryPrefix(prefix) if matches!(prefix.operator, UnaryPrefixOperator::Not(_)) => {
            prover.source(prefix.operand.span())
        }
        Expression::Binary(binary) => {
            let flipped = match binary.operator {
                BinaryOperator::LessThan(_) => ">=",
                BinaryOperator::LessThanOrEqual(_) => ">",
                BinaryOperator::GreaterThan(_) => "<=",
                BinaryOperator::GreaterThanOrEqual(_) => "<",
                BinaryOperator::Equal(_) => "!=",
                BinaryOperator::NotEqual(_) => "==",
                _ => return format!("!({})", prover.source(condition.span())),
            };
            format!("{} {flipped} {}", prover.source(binary.lhs.span()), prover.source(binary.rhs.span()))
        }
        _ => format!("!{}", prover.source(condition.span())),
    }
}
