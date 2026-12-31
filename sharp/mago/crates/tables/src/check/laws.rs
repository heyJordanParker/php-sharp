//! What a law's body may hold, and the smaller value each call of a law on itself passes, spec section 28.

use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::Name;
use crate::declarations::At;
use crate::types::INT;
use crate::types::Shape;

/// How a call passes a smaller value of the parameter at a place.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    /// A list's rest, from a list pattern that holds an element besides it.
    Rest,
    /// An int one down, above the bound.
    Down(Bound),
    /// An int one up, below the bound.
    Up(Bound),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bound {
    Literal(i64),
    Parameter(usize),
}

/// What the conditions and patterns on the way to a statement show.
#[derive(Clone, Default)]
struct Path {
    facts: Vec<(usize, Step)>,
    /// Each name a list pattern binds to the rest of a list parameter.
    rests: Vec<(Name, usize)>,
}

struct Walk {
    class: u32,
    law: Name,
    parameters: usize,
    path: Path,
    /// The parameter the first call of the law on itself makes smaller, and how.
    step: Option<(usize, Step)>,
}

impl Checker<'_> {
    /// Refuses what the body of the law `law` of `class` may not hold, and each call of the law on itself that passes
    /// no smaller value. The law's parameters are its locals.
    pub(super) fn law_body(&mut self, class: u32, law: Name, body: At) {
        let mut walk = Walk { class, law, parameters: self.locals.len(), path: Path::default(), step: None };
        self.law_statement(&mut walk, body);
    }

    fn law_statements(&mut self, walk: &mut Walk, statements: &[At]) {
        let outer = walk.path.clone();
        for &statement in statements {
            self.law_statement(walk, statement);
            // After an `if` whose branch ends the block, what follows knows its condition is false.
            if let Some((condition, then, None)) = self.law_if(statement)
                && self.law_ends(then)
            {
                walk.path = self.law_branch(walk, &walk.path, condition, false);
            }
        }
        walk.path = outer;
    }

    /// The condition of an `if`, its statement, and its `else`, where it has no `else if` clause.
    fn law_if(&self, at: At) -> Option<(At, At, Option<At>)> {
        if self.kind(at) != NodeKind::If {
            return None;
        }
        let parts = self.parts(at);
        let body = *self.parts(*parts.get(1)?).first()?;
        if self.kind(body) != NodeKind::IfStatementBody {
            return None;
        }
        let (mut then, mut otherwise) = (None, None);
        for part in self.parts(body) {
            match self.kind(part) {
                NodeKind::IfStatementBodyElseIfClause => return None,
                NodeKind::IfStatementBodyElseClause => otherwise = self.parts(part).first().copied(),
                _ => then = Some(part),
            }
        }

        Some((*parts.first()?, then?, otherwise))
    }

    fn law_ends(&self, at: At) -> bool {
        match self.kind(at) {
            NodeKind::Return => true,
            NodeKind::Block => self.parts(at).last().is_some_and(|&last| self.law_ends(last)),
            _ => false,
        }
    }

    fn law_statement(&mut self, walk: &mut Walk, at: At) {
        let parts = self.parts(at);
        match self.kind(at) {
            NodeKind::Block => self.law_statements(walk, &parts),
            NodeKind::Return if parts.is_empty() => {}
            NodeKind::LocalDeclaration => {}
            NodeKind::If => {
                let Some((condition, then, otherwise)) = self.law_if(at) else {
                    self.found("invalid-law", at);
                    return;
                };
                for (holds, one) in [(true, Some(then)), (false, otherwise)] {
                    let Some(one) = one else {
                        continue;
                    };
                    let taken = self.law_branch(walk, &walk.path, condition, holds);
                    let outer = std::mem::replace(&mut walk.path, taken);
                    self.law_statement(walk, one);
                    walk.path = outer;
                }
            }
            NodeKind::PatternMatch => self.law_match(walk, &parts),
            NodeKind::ExpressionStatement => match parts.first() {
                Some(&one) if self.kind(one) == NodeKind::PatternMatch => {
                    let arms = self.parts(one);
                    self.law_match(walk, &arms);
                }
                Some(&one) => self.law_call(walk, at, one),
                None => {}
            },
            _ => self.found("invalid-law", at),
        }
    }

    fn law_match(&mut self, walk: &mut Walk, parts: &[At]) {
        let Some((&matched, arms)) = parts.split_first() else {
            return;
        };
        let mut missed = walk.path.clone();
        for &arm in arms {
            for inner in self.parts(arm) {
                let mut taken = missed.clone();
                if let Some(pattern) = self.child(inner, NodeKind::Pattern) {
                    taken.facts.extend(self.law_pattern_fact(walk, matched, pattern, true));
                    taken.rests.extend(self.law_rest(walk, matched, pattern));
                    if self.child(inner, NodeKind::MatchGuard).is_none() {
                        missed.facts.extend(self.law_pattern_fact(walk, matched, pattern, false));
                    }
                }
                let block =
                    self.child(inner, NodeKind::PatternMatchArmBody).and_then(|body| self.child(body, NodeKind::Block));
                let Some(block) = block else {
                    self.found("invalid-law", arm);
                    continue;
                };
                let outer = std::mem::replace(&mut walk.path, taken);
                self.law_statement(walk, block);
                walk.path = outer;
            }
        }
    }

    /// A call statement of a law's body, which calls a law.
    fn law_call(&mut self, walk: &mut Walk, statement: At, call: At) {
        if let Some(class) = self.called_law(call) {
            let arguments = self.child(call, NodeKind::ArgumentList).map_or_else(Vec::new, |list| self.parts(list));
            let placed = arguments.iter().find(|&&one| {
                self.kind(one) == NodeKind::NamedArgument
                    || self.kind(one) == NodeKind::PositionalArgument && self.name(one) != 0
            });
            if let Some(&argument) = placed {
                self.found("invalid-law", argument);
            } else if class == walk.class && self.parts(call).get(1).is_some_and(|&one| self.name(one) == walk.law) {
                let values: Vec<At> = arguments.iter().filter_map(|&one| self.parts(one).last().copied()).collect();
                let passed = self.law_smaller(walk, &values);
                match (passed, walk.step) {
                    (Some(passed), None) => walk.step = Some(passed),
                    (Some(passed), Some(first)) if passed == first => {}
                    _ => self.found("law-recursion", call),
                }
            }
        } else if !self.bare_law_call(walk, call) {
            self.found("invalid-law", statement);
        }
    }

    /// The class of the law `call` calls through a class's name.
    pub(super) fn called_law(&mut self, call: At) -> Option<u32> {
        if self.kind(call) != NodeKind::MethodCall {
            return None;
        }
        let &[before, after, ..] = self.parts(call).as_slice() else {
            return None;
        };
        if self.kind(before) != NodeKind::ConstantAccess {
            return None;
        }
        let named = *self.parts(before).first()?;
        let class = self.class_named(self.name(named), named)?;

        self.declarations.laws.contains_key(&(class, self.name(after))).then_some(class)
    }

    /// Whether `call` is a bare call of a law of the class, whose own refusal names the call to write.
    fn bare_law_call(&mut self, walk: &Walk, call: At) -> bool {
        if self.kind(call) != NodeKind::FunctionCall {
            return false;
        }
        let Some(&before) = self.parts(call).first() else {
            return false;
        };
        let named = self.parts(before).first().copied().unwrap_or(before);
        let short = self.short_name(self.name(named));

        self.local(short).is_none() && self.declarations.laws.contains_key(&(walk.class, short))
    }

    /// The place of the parameter `at` reads.
    fn law_parameter(&mut self, walk: &Walk, at: At) -> Option<usize> {
        let name = self.law_read(at)?;

        self.local(name).filter(|&place| place < walk.parameters)
    }

    /// The name the bare name `at` reads.
    fn law_read(&mut self, at: At) -> Option<Name> {
        let at = self.unwrapped(at);
        if self.kind(at) != NodeKind::ConstantAccess {
            return None;
        }
        let named = *self.parts(at).first()?;

        Some(self.short_name(self.name(named)))
    }

    fn unwrapped(&self, mut at: At) -> At {
        while self.kind(at) == NodeKind::Parenthesized {
            let Some(&inner) = self.parts(at).first() else {
                break;
            };
            at = inner;
        }

        at
    }

    fn law_int(&mut self, walk: &Walk, at: At) -> Option<usize> {
        self.law_parameter(walk, at).filter(|&place| self.now.types[place] == INT)
    }

    fn law_literal(&mut self, at: At) -> Option<i64> {
        let at = self.unwrapped(at);
        if let &[operator, value] = self.parts(at).as_slice()
            && self.kind(at) == NodeKind::UnaryPrefix
        {
            return (self.text(self.name(operator)) == b"-").then(|| self.integer(value)?.checked_neg()).flatten();
        }

        self.integer(at)
    }

    /// The path into the branch of `condition` where it is `holds`.
    fn law_branch(&mut self, walk: &Walk, path: &Path, condition: At, holds: bool) -> Path {
        let mut taken = path.clone();
        taken.facts.extend(self.law_facts(walk, condition, holds));
        let condition = self.unwrapped(condition);
        if holds
            && let &[value, pattern] = self.parts(condition).as_slice()
            && self.kind(condition) == NodeKind::Is
        {
            taken.rests.extend(self.law_rest(walk, value, pattern));
        }

        taken
    }

    fn law_facts(&mut self, walk: &Walk, condition: At, holds: bool) -> Vec<(usize, Step)> {
        let condition = self.unwrapped(condition);
        let parts = self.parts(condition);
        match (self.kind(condition), parts.as_slice()) {
            (NodeKind::UnaryPrefix, &[operator, operand]) if self.text(self.name(operator)) == b"!" => {
                self.law_facts(walk, operand, !holds)
            }
            (NodeKind::Binary, &[left, operator, right]) => {
                let operator = self.name(operator);
                let written = self.text(operator);
                if written == b"&&" && holds || written == b"||" && !holds {
                    let mut facts = self.law_facts(walk, left, holds);
                    facts.extend(self.law_facts(walk, right, holds));
                    return facts;
                }
                let fact = match (self.law_int(walk, left), self.law_int(walk, right)) {
                    (Some(parameter), _) => self.law_comparison(walk, parameter, operator, right, holds, false),
                    (None, Some(parameter)) => self.law_comparison(walk, parameter, operator, left, holds, true),
                    (None, None) => None,
                };
                fact.into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// What `parameter OPERATOR other`, or `other OPERATOR parameter` when `swapped`, shows where it is `holds`. A
    /// parameter bound takes only `>` and `<`, since a parameter may be the end of the range.
    fn law_comparison(
        &mut self,
        walk: &Walk,
        parameter: usize,
        operator: Name,
        other: At,
        holds: bool,
        swapped: bool,
    ) -> Option<(usize, Step)> {
        let (above, inclusive) = match (self.text(operator), swapped) {
            (b">", false) | (b"<", true) => (true, false),
            (b">=", false) | (b"<=", true) => (true, true),
            (b"<", false) | (b">", true) => (false, false),
            (b"<=", false) | (b">=", true) => (false, true),
            _ => return None,
        };
        // Where the comparison fails, the opposite one holds.
        let (above, inclusive) = if holds { (above, inclusive) } else { (!above, !inclusive) };
        let bound = match (self.law_int(walk, other), self.law_literal(other)) {
            (Some(bound), _) if !inclusive && bound != parameter => Bound::Parameter(bound),
            (_, Some(value)) => Bound::Literal(match (inclusive, above) {
                (false, _) => value,
                (true, true) => value.checked_sub(1)?,
                (true, false) => value.checked_add(1)?,
            }),
            _ => return None,
        };

        Some((parameter, if above { Step::Down(bound) } else { Step::Up(bound) }))
    }

    /// What a comparison pattern of `matched` shows where it is `holds`.
    fn law_pattern_fact(&mut self, walk: &Walk, matched: At, pattern: At, holds: bool) -> Option<(usize, Step)> {
        let parameter = self.law_int(walk, matched)?;
        let comparison = self.child(pattern, NodeKind::ComparisonPattern)?;
        let &[operator, value] = self.parts(comparison).as_slice() else {
            return None;
        };

        self.law_comparison(walk, parameter, self.name(operator), value, holds, false)
    }

    /// The name `pattern` binds to the rest of the list parameter `subject` reads, when it holds an element besides it.
    fn law_rest(&mut self, walk: &Walk, subject: At, mut pattern: At) -> Option<(Name, usize)> {
        let parameter = self.law_parameter(walk, subject)?;
        if self.types.shape(self.now.types[parameter]) != Shape::List {
            return None;
        }
        let list = loop {
            let inner = *self.parts(pattern).first()?;
            match self.kind(inner) {
                NodeKind::ListPattern => break inner,
                NodeKind::Pattern | NodeKind::ParenthesizedPattern => pattern = inner,
                _ => return None,
            }
        };
        let elements = self.parts(list);
        let rest = elements.iter().find_map(|&element| self.child(element, NodeKind::RestPattern))?;
        let bound = self.child(rest, NodeKind::LocalIdentifier)?;

        (elements.len() > 1).then(|| (self.name(bound), parameter))
    }

    /// The parameter one of `values` passes a smaller value of in its own place, and how.
    fn law_smaller(&mut self, walk: &Walk, values: &[At]) -> Option<(usize, Step)> {
        for (place, &value) in values.iter().enumerate() {
            if let Some(name) = self.law_read(value) {
                if walk.path.rests.iter().any(|&(rest, parameter)| rest == name && parameter == place) {
                    return Some((place, Step::Rest));
                }
                continue;
            }
            let value = self.unwrapped(value);
            let &[left, operator, right] = self.parts(value).as_slice() else {
                continue;
            };
            if self.kind(value) != NodeKind::Binary {
                continue;
            }
            let written = self.text(self.name(operator)).to_vec();
            let (operand, down) = match written.as_slice() {
                b"-" if self.law_literal(right) == Some(1) => (left, true),
                b"+" if self.law_literal(right) == Some(1) => (left, false),
                b"+" if self.law_literal(left) == Some(1) => (right, false),
                _ => continue,
            };
            if self.law_int(walk, operand) != Some(place) {
                continue;
            }
            for &(parameter, step) in walk.path.facts.iter().rev() {
                let bound = match step {
                    Step::Down(bound) if down => bound,
                    Step::Up(bound) if !down => bound,
                    _ => continue,
                };
                // A parameter bound is passed on unchanged.
                let kept = match bound {
                    Bound::Literal(_) => true,
                    Bound::Parameter(other) => {
                        values.get(other).is_some_and(|&value| self.law_int(walk, value) == Some(other))
                    }
                };
                if parameter == place && kept {
                    return Some((place, step));
                }
            }
        }

        None
    }
}
