//! A PHP# machine's invariants, spec section 20.2, as the questions that prove each one after every entry point
//! and every move that gives its case, and the questions for the moves that break it.

use mago_codex::metadata::machine::MachineMetadata;
use mago_codex::metadata::machine::MachineMove;
use mago_span::HasSpan;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::Enum;
use mago_syntax::cst::EnumCase;
use mago_syntax::cst::EnumCaseItem;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Law as LawNode;
use mago_syntax::cst::Method;
use mago_word::Word;
use mago_word::word;

use crate::smt;
use crate::translate::Declaration;
use crate::translate::Law;
use crate::translate::Translator;
use crate::translate::Use;
use crate::translate::binder;
use crate::translate::body::Body;
use crate::translate::definition;
use crate::translate::names;
use crate::translate::parameter_name;
use crate::translate::proof::Proof;

/// The longest run of entry points and moves a trace of a broken invariant takes.
const TRACE: usize = 4;

impl Translator<'_, '_> {
    /// The case of the machine `machine` whose invariant `law` is, spec section 20.2: the case its one parameter names.
    /// None for any other law, and for a law of a class-like that is no machine.
    pub(super) fn invariant_case(&self, machine: &[u8], law: &LawNode) -> Option<Word> {
        let metadata = self.checked.types().machine(word(machine))?;
        let [parameter] = law.parameter_list.parameters.as_slice() else {
            return None;
        };
        let Some(Hint::Identifier(identifier)) = &parameter.hint else {
            return None;
        };
        let class = self.checked.names().get(identifier);

        metadata.cases.iter().map(|case| case.name).find(|case| case_class(machine, case.as_bytes()) == class)
    }

    /// The case of a machine that `parameter`'s type names, spec sections 20.2 and 28, whichever file declares the
    /// machine, as [`HeldCase`] gives it. None for a parameter of any other type.
    pub(super) fn held_case(&self, parameter: &FunctionLikeParameter) -> Option<HeldCase> {
        let Some(Hint::Identifier(identifier)) = &parameter.hint else {
            return None;
        };
        let class = word(self.checked.names().get(identifier));
        let separator = class.as_bytes().iter().rposition(|&byte| byte == b'\\')?;
        let (machine, case) = (word(&class.as_bytes()[..separator]), &class.as_bytes()[separator + 1..]);
        self.checked.types().machine(machine)?;
        if !self.reach.cases(machine).iter().any(|known| known.as_bytes() == case) {
            return None;
        }
        let reached = self.reach.class(machine)?;
        let symbol = names::full_name(reached.name.as_bytes());
        let short = names::short_name(reached.name.as_bytes());
        let use_in_machine =
            |key: String, place: String| Use { key, file: Some(reached.file), place, smaller: None, names_only: false };
        let mut uses = vec![use_in_machine(symbol.clone(), short.clone())];
        let mut invariants = Vec::new();
        for law in self.reach.invariants(class) {
            let claim = claim_of(&names::member(&symbol, law.as_bytes()));
            uses.push(use_in_machine(claim.clone(), format!("{short}.{law}")));
            invariants.push(claim);
        }

        let constructor = names::member(&symbol, case);
        let checks = self.reach.is_valid(machine).then(|| names::member(&constructor, b"$valid"));
        if let Some(checks) = &checks {
            uses.push(use_in_machine(checks.clone(), format!("{short}.valid")));
        }

        Some(HeldCase { constructor, checks, invariants, uses })
    }

    /// What a trace says of the entry point, or the move from the case `from`, that `method` is and `call` calls.
    fn step(
        &self,
        body: &mut Body<'_, '_>,
        machine: &Machine<'_, '_, '_>,
        from: Option<&[u8]>,
        method: &Method,
        call: String,
    ) -> Option<TraceStep> {
        // A run passes ints, bools, strings and values of the machine, spec section 20.2, so no value of another type.
        let small = method.parameter_list.parameters.iter().all(|parameter| {
            matches!(parameter.hint, Some(Hint::Integer(_) | Hint::Bool(_) | Hint::String(_)))
                || !self.held_cases(machine, parameter.hint.as_ref()).is_empty()
        });
        if !small {
            return None;
        }
        let parameters = method
            .parameter_list
            .parameters
            .iter()
            .map(|parameter| {
                let name = parameter.variable.name;
                let name = String::from_utf8_lossy(name.strip_prefix(b"$").unwrap_or(name)).into_owned();
                let r#type = parameter.hint.as_ref().map_or_else(|| "Unit".to_owned(), |hint| body.r#type(hint));
                let value = "trace!?";
                let mut facts: Vec<String> = body.valid(parameter.hint.as_ref(), value).into_iter().collect();
                if r#type.eq_ignore_ascii_case("int") {
                    facts.push(format!("(<= (- 1) {value}) (<= {value} 1)"));
                }
                let cases = self.held_cases(machine, parameter.hint.as_ref());
                for (held, held_case) in &machine.invariants {
                    if cases.contains(held_case) {
                        let test = machine.constructor(held_case.as_bytes());
                        let held_claim = claim_of(&names::member(machine.symbol, held.name.value));
                        let held = smt::holds(&format!("({held_claim} {value})"), true);
                        facts.push(format!("(=> ((_ is {test}) {value}) {held})"));
                    }
                }

                TraceParameter { name, r#type, facts }
            })
            .collect();
        let takes_one = method
            .parameter_list
            .parameters
            .iter()
            .any(|parameter| !self.held_cases(machine, parameter.hint.as_ref()).is_empty());
        let from = from.map(|from| machine.constructor(from));
        let starts = from.is_none() && !takes_one;

        Some(TraceStep {
            starts,
            from,
            method: String::from_utf8_lossy(method.name.value).into_owned(),
            parameters,
            call,
        })
    }

    /// The questions for a run of `steps`, an entry point and then moves, that ends in a value of the case `given` the
    /// invariant `claim` is false of, one for each length up to [`TRACE`], on small ints, spec section 20.2.
    fn traces(symbol: &str, claim: &str, given: &str, steps: &[TraceStep]) -> Vec<String> {
        (1..=TRACE)
            .map(|length| {
                let mut lines = Vec::new();
                for at in 1..=length {
                    lines.push(format!("(declare-const trace!pick{at} Int)"));
                    lines.push(format!("(declare-const trace!state{at} {symbol})"));
                    let mut ways = vec!["false".to_owned()];
                    for (place, step) in steps.iter().enumerate() {
                        if if at == 1 { !step.starts } else { step.from.is_none() } {
                            continue;
                        }
                        let mut facts = vec![format!("(= trace!pick{at} {place})")];
                        let mut arguments = Vec::new();
                        if let Some(from) = &step.from {
                            let before = format!("trace!state{}", at - 1);
                            facts.push(format!("((_ is {from}) {before})"));
                            arguments.push(before);
                        }
                        for parameter in &step.parameters {
                            let value = format!("trace!{at}!{place}!{}", parameter.name);
                            lines.push(format!("(declare-const {value} {})", parameter.r#type));
                            facts.extend(parameter.facts.iter().map(|fact| fact.replace("trace!?", &value)));
                            arguments.push(value);
                        }
                        let call = &step.call;
                        let made = if arguments.is_empty() {
                            call.clone()
                        } else {
                            format!("({call} {})", arguments.join(" "))
                        };
                        facts.push(format!("((_ is ok) {made}) (= trace!state{at} (got {made}))"));
                        ways.push(format!("(and {})", facts.join(" ")));
                    }
                    lines.push(format!("(assert (or {}))", ways.join(" ")));
                }
                let kept = smt::holds(&format!("({claim} trace!state{length})"), true);
                lines.push(format!("(assert ((_ is {given}) trace!state{length}))"));
                lines.push(format!("(assert (not {kept}))"));

                lines.join("\n")
            })
            .collect()
    }

    /// The invariants of the machine `r#enum`, spec section 20.2, each a law whose one parameter is one of its cases.
    /// Each one's claim is `<law>.«$claim»`, which computes whether it holds of a value, and its statement says that the
    /// claim holds of each value of its case an entry point gives, and of each one a move gives from a case whose own
    /// invariants hold. Only entry points and moves build a case, so each value of the machine an entry point takes
    /// holds the invariants of its case too.
    pub(super) fn invariants(
        &mut self,
        r#enum: &Enum,
        machine: &MachineMetadata,
        full: Word,
        symbol: &str,
        short: &str,
    ) {
        let invariants: Vec<(&LawNode, Word)> = r#enum
            .members
            .iter()
            .filter_map(|member| match member {
                ClassLikeMember::Law(law) => Some((law, self.invariant_case(full.as_bytes(), law)?)),
                _ => None,
            })
            .collect();
        if invariants.is_empty() {
            return;
        }

        for (law, _) in &invariants {
            self.claim(full, symbol, short, law);
        }
        let machine = Machine { r#enum, metadata: machine, invariants, full, symbol };
        for (law, case) in &machine.invariants {
            let key = names::member(symbol, law.name.value);
            let claim = claim_of(&key);
            let mut body = Body::new(self.checked, self.reach, full, short.to_owned());
            let mut uses = vec![self.own_use(&claim, short.to_owned())];
            let mut closes = Vec::new();
            let mut after = Vec::new();
            let mut splits = Vec::new();
            for (held, _) in &machine.invariants {
                uses.push(self.own_use(&claim_of(&names::member(symbol, held.name.value)), short.to_owned()));
            }
            let given = machine.constructor(case.as_bytes());
            let mut ask = |from: Option<&[u8]>, method: &Method, call: &str| {
                let mut lines = Vec::new();
                let mut arguments = Vec::new();
                if let Some(from) = from {
                    lines.push(format!("(declare-const this {symbol})"));
                    lines.push(format!("(assert ((_ is {}) this))", machine.constructor(from)));
                    let fields = machine.cases().filter(|case| case.item.name().value == from).flat_map(case_fields);
                    for (field, hint) in fields {
                        let accessor = names::member(&machine.constructor(from), field);
                        if let Some(valid) = body.valid(hint, &format!("({accessor} this)")) {
                            lines.push(format!("(assert {valid})"));
                        }
                    }
                    for (held, _) in machine.invariants.iter().filter(|(_, held)| held.as_bytes() == from) {
                        let held_claim = claim_of(&names::member(symbol, held.name.value));
                        let held = smt::holds(&format!("({held_claim} this)"), true);
                        lines.push(format!("(assert {held})"));
                    }
                    arguments.push("this".to_owned());
                }
                for parameter in method.parameter_list.parameters.iter() {
                    let value = parameter_name(parameter);
                    let r#type = parameter.hint.as_ref().map_or_else(|| "Unit".to_owned(), |hint| body.r#type(hint));
                    lines.push(format!("(declare-const {value} {type})"));
                    if let Some(valid) = body.valid(parameter.hint.as_ref(), &value) {
                        lines.push(format!("(assert {valid})"));
                    }
                    let cases = self.held_cases(&machine, parameter.hint.as_ref());
                    for (held, held_case) in &machine.invariants {
                        if cases.contains(held_case) {
                            let test = machine.constructor(held_case.as_bytes());
                            let held_claim = claim_of(&names::member(symbol, held.name.value));
                            let held = smt::holds(&format!("({held_claim} {value})"), true);
                            lines.push(format!("(assert (=> ((_ is {test}) {value}) {held}))"));
                        }
                    }
                    arguments.push(value);
                }
                let made =
                    if arguments.is_empty() { call.to_owned() } else { format!("({call} {})", arguments.join(" ")) };
                let kept = smt::holds(&format!("({claim} (got {made}))"), true);
                lines
                    .push(format!("(assert (not (=> (and ((_ is ok) {made}) ((_ is {given}) (got {made}))) {kept})))"));
                // One question for each case of each value of the machine the call takes, so a refusal names it.
                let mut parts: Vec<(Vec<String>, Vec<String>)> = vec![(Vec::new(), Vec::new())];
                for parameter in method.parameter_list.parameters.iter() {
                    let cases = self.held_cases(&machine, parameter.hint.as_ref());
                    if cases.len() < 2 {
                        continue;
                    }
                    let value = parameter_name(parameter);
                    let name = parameter.variable.name;
                    let name = String::from_utf8_lossy(name.strip_prefix(b"$").unwrap_or(name)).into_owned();
                    parts = parts
                        .iter()
                        .flat_map(|(tests, split)| {
                            cases.iter().map(|case| {
                                let test = machine.constructor(case.as_bytes());
                                let test = format!("(assert ((_ is {test}) {value}))");
                                let written = format!("{name} is {short}.{}", String::from_utf8_lossy(case.as_bytes()));

                                ([tests.as_slice(), &[test]].concat(), [split.as_slice(), &[written]].concat())
                            })
                        })
                        .collect();
                }
                for (tests, split) in parts {
                    // The claim is a case's last command, which the second check of a proof holds the other way round.
                    let mut asked = lines.clone();
                    let claim = asked.len() - 1;
                    asked.splice(claim..claim, tests);
                    closes.push(asked.join("\n"));
                    after.push(written_call(method));
                    splits.push(split);
                }
            };
            for entry in machine.metadata.entry_points.iter().filter(|entry| entry.to.contains(case)) {
                let Some(method) = machine.entry_point(entry.name) else {
                    continue;
                };
                let entry_key = names::member(symbol, method.name.value);
                uses.push(self.own_use(&entry_key, short.to_owned()));
                ask(None, method, &entry_key);
            }
            for from in machine.cases() {
                for (r#move, method, move_key) in machine.moves_from(from) {
                    if r#move.to.contains(case) {
                        uses.push(self.own_use(&move_key, short.to_owned()));
                        ask(Some(from.item.name().value), method, &move_key);
                    }
                }
            }
            let mut steps = Vec::new();
            for entry in &machine.metadata.entry_points {
                let Some(method) = machine.entry_point(entry.name) else {
                    continue;
                };
                let call = names::member(symbol, method.name.value);
                uses.push(self.own_use(&call, short.to_owned()));
                steps.extend(self.step(&mut body, &machine, None, method, call));
            }
            for from in machine.cases() {
                for (_, method, call) in machine.moves_from(from) {
                    uses.push(self.own_use(&call, short.to_owned()));
                    steps.extend(self.step(&mut body, &machine, Some(from.item.name().value), method, call));
                }
            }
            let traces = Self::traces(symbol, &claim, &given, &steps);
            let steps = steps
                .into_iter()
                .map(|step| (step.method, step.parameters.into_iter().map(|parameter| parameter.name).collect()))
                .collect();
            self.translation.laws.push(Law {
                name: String::from_utf8_lossy(law.name.value).into_owned(),
                statement: key,
                span: law.name.span,
                proof: Proof {
                    closes,
                    uses,
                    after,
                    splits,
                    claim: self.written_claim(law),
                    traces,
                    steps,
                    ..Proof::default()
                },
                broken: None,
                test: None,
            });
        }
    }

    /// Declares `<law>.«$claim»`, as [`Self::claim_definition`] gives it, which a machine's invariant states.
    fn claim(&mut self, full: Word, symbol: &str, short: &str, law: &LawNode) {
        let claim = self.claim_definition(full, symbol, short, law);
        self.translation.declarations.push(claim);
    }

    /// `<law>.«$claim»`, the claim of `law` of the class-like `full`: whether it holds of its parameters' values,
    /// computing ints exactly, as a law's claim does. A value its `when` condition is false of holds it.
    fn claim_definition(&self, full: Word, symbol: &str, short: &str, law: &LawNode) -> Declaration {
        let place = format!("{short}.{}", String::from_utf8_lossy(law.name.value));
        let mut lines = Vec::new();
        let (mut uses, mut unmodeled) = (Vec::new(), Vec::new());
        if let Some(condition) = &law.condition {
            let mut computed = Body::for_law(self.checked, self.reach, full, place.clone(), law);
            computed.computes_exactly();
            let (condition_lines, terms, condition_uses, condition_unmodeled) =
                computed.terms(&[], &[condition.expression]);
            lines.extend(condition_lines);
            lines.push(smt::branch(&format!("(not {})", terms[0])));
            lines.push(smt::ret("true"));
            lines.push(smt::END.to_owned());
            uses.extend(condition_uses);
            unmodeled.extend(condition_unmodeled);
        }
        let mut body = Body::for_law(self.checked, self.reach, full, place, law);
        let binders: Vec<String> =
            law.parameter_list.parameters.iter().map(|parameter| binder(&mut body, parameter)).collect();
        body.computes_exactly();
        let (claim_lines, claim_uses, claim_unmodeled) = body.expression_body(law.claim);
        lines.extend(claim_lines);
        uses.extend(claim_uses);
        unmodeled.extend(claim_unmodeled);

        let key = claim_of(&names::member(symbol, law.name.value));
        definition(key, law.name.span, &binders, "Bool", (lines, uses, unmodeled), None)
    }

    /// An invariant's claim as PHP# writes it.
    fn written_claim(&self, law: &LawNode) -> String {
        let span = law.claim.span();
        let claim = self.checked.file().contents().get(span.start.offset as usize..span.end.offset as usize);

        claim.map(|claim| String::from_utf8_lossy(claim).into_owned()).unwrap_or_default()
    }

    pub(super) fn own_use(&self, key: &str, place: String) -> Use {
        Use { key: key.to_owned(), file: Some(self.translation.file), place, smaller: None, names_only: false }
    }

    /// The cases of `machine` a parameter of the type `hint` may hold, spec section 20.2: each of them for the machine
    /// itself, the one it names for a case, and each one a union of its cases joins. None for any other type.
    fn held_cases(&self, machine: &Machine<'_, '_, '_>, hint: Option<&Hint>) -> Vec<Word> {
        match hint {
            Some(Hint::Identifier(identifier)) => {
                let class = self.checked.names().get(identifier);

                machine
                    .metadata
                    .cases
                    .iter()
                    .map(|case| case.name)
                    .filter(|case| {
                        class == machine.full.as_bytes()
                            || class == case_class(machine.full.as_bytes(), case.as_bytes())
                    })
                    .collect()
            }
            Some(Hint::Parenthesized(parenthesized)) => self.held_cases(machine, Some(parenthesized.hint)),
            Some(Hint::Union(union)) => {
                let left = self.held_cases(machine, Some(union.left));
                let right = self.held_cases(machine, Some(union.right));
                if left.is_empty() || right.is_empty() {
                    return Vec::new();
                }

                [left, right].concat()
            }
            _ => Vec::new(),
        }
    }
}

/// An entry point or a move as a trace takes it: the constructor it moves from, its method's name, its parameters and
/// the call that makes the next value.
struct TraceStep {
    /// Whether a run may start with it: an entry point that takes no value of the machine.
    starts: bool,
    from: Option<String>,
    method: String,
    parameters: Vec<TraceParameter>,
    call: String,
}

/// A parameter of a trace's step, with what holds of its value, written `trace!?`.
struct TraceParameter {
    name: String,
    r#type: String,
    facts: Vec<String>,
}

/// A machine whose invariants a translation proves, spec section 20.2: its declaration, its graph, each invariant with
/// the case it is about, its fully qualified PHP name, and its name as the law checker writes it.
struct Machine<'machine, 'ast, 'arena> {
    r#enum: &'ast Enum<'arena>,
    metadata: &'machine MachineMetadata,
    invariants: Vec<(&'ast LawNode<'arena>, Word)>,
    full: Word,
    symbol: &'machine str,
}

impl<'machine, 'ast, 'arena> Machine<'machine, 'ast, 'arena> {
    /// Its cases, in the order it declares them.
    fn cases(&self) -> impl Iterator<Item = &'ast EnumCase<'arena>> + use<'machine, 'ast, 'arena> {
        self.r#enum.members.iter().filter_map(|member| match member {
            ClassLikeMember::EnumCase(case) => Some(case),
            _ => None,
        })
    }

    /// The constructor of its case `case`: `Shop.OrderStatus.Paid`.
    fn constructor(&self, case: &[u8]) -> String {
        names::member(self.symbol, case)
    }

    /// The method of its entry point `name`.
    fn entry_point(&self, name: Word) -> Option<&'ast Method<'arena>> {
        self.r#enum.members.iter().find_map(|member| match member {
            ClassLikeMember::Method(method) if method.is_static() && method.name.value == name.as_bytes() => {
                Some(method)
            }
            _ => None,
        })
    }

    /// Each move from its case `from`, with its method and the definition the method is: one of the case's block,
    /// `Shop.OrderStatus.Draft.pay`, or one of the machine's body, `Shop.OrderStatus.cancel`, which a move of the
    /// case's block of its name replaces.
    fn moves_from(&self, from: &'ast EnumCase<'arena>) -> Vec<(&'machine MachineMove, &'ast Method<'arena>, String)> {
        let case = from.item.name().value;
        let own = |name: &[u8]| {
            from.members().iter().find_map(|member| match member {
                ClassLikeMember::Method(method) if method.name.value == name => Some(method),
                _ => None,
            })
        };
        let mut moves = Vec::new();
        for r#move in self.metadata.moves.iter().filter(|r#move| r#move.from.iter().any(|from| from.as_bytes() == case))
        {
            match own(r#move.name.as_bytes()) {
                Some(method) if method.name.span == r#move.span => {
                    moves.push((r#move, method, names::member(&names::member(self.symbol, case), method.name.value)));
                }
                Some(_) => {}
                None => {
                    let declared = self.r#enum.members.iter().find_map(|member| match member {
                        ClassLikeMember::Method(method) if method.name.span == r#move.span => Some(method),
                        _ => None,
                    });
                    if let Some(method) = declared {
                        moves.push((r#move, method, names::member(self.symbol, method.name.value)));
                    }
                }
            }
        }

        moves
    }
}

/// A value of one case of a machine, as a law that takes it states it, spec sections 20.2 and 28: one the case's
/// constructor built, and keeping each invariant of the case, since a move gives only a
/// value that keeps them and `Json.parse<T>` checks them of each value it builds. So the law holds for each value a
/// program holds, and its proof reads the case's fields, never another case.
pub(super) struct HeldCase {
    /// The constructor of the case: `App.Store.OrderStatus.Refunded`.
    constructor: String,
    /// What each field of the case keeps, as its machine declares it.
    checks: Option<String>,
    /// The claim of each invariant of the case: `App.Store.OrderStatus.paidIsPositive.«$claim»`.
    pub(super) invariants: Vec<String>,
    /// The machine's type, whose constructor builds the value, and each claim.
    pub(super) uses: Vec<Use>,
}

impl HeldCase {
    /// The premises a law states of its parameter `value` of the case: the case's constructor built it from its fields,
    /// `∀ «paid.cents», «paid» = Shop.Order.Paid «paid.cents»`, and it keeps each invariant of the case.
    pub(super) fn premises(&self, value: &str) -> Vec<String> {
        let built = smt::is(value, &format!("({})", self.constructor));
        std::iter::once(built)
            .chain(self.checks.iter().map(|checks| format!("({checks} {value})")))
            .chain(self.invariants.iter().map(|claim| smt::holds(&format!("({claim} {value})"), true)))
            .collect()
    }
}

/// The full name of the class the case `case` of the enum `full` runs as, spec section 20: `Shop\OrderStatus\Paid`.
pub(super) fn case_class(full: &[u8], case: &[u8]) -> Vec<u8> {
    [full, b"\\", case].concat()
}

/// The fields of `case`, each by its name without `$` and its type: none for a case that carries no data.
fn case_fields<'case, 'arena>(case: &'case EnumCase<'arena>) -> Vec<(&'case [u8], Option<&'case Hint<'arena>>)> {
    match &case.item {
        EnumCaseItem::Data(item) => item
            .parameter_list
            .parameters
            .iter()
            .map(|field| (field.variable.name.strip_prefix(b"$").unwrap_or(field.variable.name), field.hint.as_ref()))
            .collect(),
        _ => Vec::new(),
    }
}

/// A call of `method` as an error names it, with its parameters by name: `pay(cents)`.
fn written_call(method: &Method) -> String {
    let parameters: Vec<String> = method
        .parameter_list
        .parameters
        .iter()
        .map(|parameter| {
            String::from_utf8_lossy(parameter.variable.name.strip_prefix(b"$").unwrap_or(parameter.variable.name))
                .into_owned()
        })
        .collect();

    format!("{}({})", String::from_utf8_lossy(method.name.value), parameters.join(", "))
}

/// `<law>.«$claim»`, the claim of the law whose name is `law`.
fn claim_of(law: &str) -> String {
    format!("{law}.«$claim»")
}
