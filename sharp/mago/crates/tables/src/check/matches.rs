//! Whether the arms of a `match` handle each value of what it matches, once.

use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::NULL;
use crate::types::Shape;
use crate::types::TEXT;
use crate::types::TypeId;

/// One of the values a `match` can be asked to handle.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Value {
    Null,
    Case(u32),
    Class(TypeId),
}

/// What a matched type lists.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Set {
    /// The cases of an enum, or the implementers of a sealed interface: no `default` stands for one of them.
    Closed,
    /// The members of a union of classes, which a `default` may stand for.
    Union,
}

impl Checker<'_> {
    /// Refuses each arm after the first that takes a case of a value nothing declares, which today's check takes to
    /// be no value once one case has not matched. No case closes such a value, so the `match` needs a `default`.
    pub(super) fn after_one_case(&mut self, at: At, arms: &[At]) {
        let mut taken = false;
        let mut fallback = false;
        for &arm in arms {
            for inner in self.parts(arm) {
                fallback |= self.kind(inner) == NodeKind::PatternMatchDefaultArm;
                let Some(pattern) = self.child(inner, NodeKind::Pattern).and_then(|one| self.cased(one)) else {
                    continue;
                };
                if taken {
                    self.found("unreachable-match-arm", pattern);
                }
                taken = true;
            }
        }
        if taken && !fallback {
            self.found_once("match-not-exhaustive", at);
        }
    }

    /// The case the pattern at `pattern` takes, where it takes one.
    fn cased(&mut self, pattern: At) -> Option<At> {
        let mut at = pattern;
        loop {
            let cased = match self.kind(at) {
                NodeKind::Hint => self.case(at).is_some(),
                _ => self.case_named(at).is_some(),
            };
            if cased {
                return Some(at);
            }
            at = *self.parts(at).first()?;
        }
    }

    /// Refuses the arms of the `match` at `at` over `matched`, a value of `of`, that miss a value or handle it twice.
    pub(super) fn exhaustive(&mut self, at: At, matched: At, of: TypeId, arms: &[At]) {
        let held = self.types.without(of, NULL);
        let Some((set, mut left)) = self.closed_set(held) else {
            return;
        };
        if self.types.holds(of, NULL) {
            left.push(Value::Null);
        }
        let all = left.clone();
        self.tested_already(matched, &mut left);
        let ruled: Vec<Value> = all.into_iter().filter(|value| !left.contains(value)).collect();

        let mut fallback = None;
        let mut covering = None;
        let mut handled = Vec::new();
        for &arm in arms {
            for inner in self.parts(arm) {
                if self.kind(inner) == NodeKind::PatternMatchDefaultArm {
                    fallback = Some(inner);
                    continue;
                }
                // A guard may refuse any value of its arm.
                if self.child(inner, NodeKind::MatchGuard).is_some() {
                    continue;
                }
                let Some(pattern) = self.child(inner, NodeKind::Pattern) else {
                    continue;
                };
                let mut taken = Vec::new();
                self.covers(pattern, &left, &mut taken);
                if taken.is_empty() {
                    // An arm for only what a test above ruled out is never reached.
                    self.covers(pattern, &ruled, &mut taken);
                    if !taken.is_empty() {
                        self.found_once("redundant-comparison", at);
                        self.found("impossible-type-comparison", pattern);
                        self.found("unreachable-match-arm", pattern);
                    }
                    continue;
                }
                // Today's check says nothing of a second arm for a case with values, whose names differ.
                let bound = matches!(taken[0], Value::Case(_)) && self.child(pattern, NodeKind::TypePattern).is_some();
                if !bound && taken.iter().all(|value| handled.contains(value)) {
                    self.found("impossible-type-comparison", pattern);
                    if matches!(taken[0], Value::Class(_)) {
                        self.found("unreachable-match-arm", pattern);
                    }
                    continue;
                }
                covering = Some(pattern);
                handled.extend(taken);
            }
        }

        let missed = left.iter().filter(|value| !handled.contains(value)).count();
        match fallback {
            Some(fallback) if left.is_empty() && !ruled.is_empty() => {
                self.found("match-default-arm-always-executed", fallback);
            }
            Some(fallback) if missed > 0 && set == Set::Closed => self.found("match-not-exhaustive", fallback),
            Some(_) if missed == 0 => {
                if let Some(covering) = covering {
                    self.found("match-arm-always-true", covering);
                }
            }
            None if missed > 0 => self.found("match-not-exhaustive", at),
            _ => {}
        }
    }

    /// The values of `of` when it is a closed set of them.
    fn closed_set(&mut self, of: TypeId) -> Option<(Set, Vec<Value>)> {
        match self.types.shape(of) {
            Shape::Union => {
                let members = self.types.all[of as usize].arguments.clone();
                let classes = members.iter().all(|&one| self.types.shape(one) == Shape::Class);

                classes.then(|| (Set::Union, members.iter().map(|&one| Value::Class(one)).collect()))
            }
            Shape::Class => {
                let class = self.types.all[of as usize].key;
                let kind = self.declarations.classes[class as usize].kind;
                match kind {
                    NodeKind::Enum => {
                        let cases = self.declarations.classes[class as usize]
                            .members
                            .values()
                            .copied()
                            .filter(|&member| self.declarations.members[member as usize].sort == Sort::Case)
                            .map(Value::Case)
                            .collect();

                        Some((Set::Closed, cases))
                    }
                    NodeKind::Interface
                        if self.text(self.name(self.declarations.classes[class as usize].at)) == b"sealed" =>
                    {
                        Some((Set::Closed, self.implementers(of)))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Each class of the project that is an `of`.
    fn implementers(&mut self, of: TypeId) -> Vec<Value> {
        let mut found = Vec::new();
        for class in 0..self.declarations.classes.len() as u32 {
            let kind = self.declarations.classes[class as usize].kind;
            if !matches!(kind, NodeKind::Class | NodeKind::Struct | NodeKind::Enum)
                || self.declarations.classes[class as usize].above.is_empty()
            {
                continue;
            }
            let one = self.instance(class);
            if self.fits(one, of) {
                found.push(Value::Class(one));
            }
        }

        found
    }

    /// Takes from `left` what a test above the `match` already ruled out of the local it matches.
    fn tested_already(&mut self, matched: At, left: &mut Vec<Value>) {
        let Some(local) = self.read(matched) else {
            return;
        };
        let ruled: Vec<u64> = self
            .known
            .iter()
            .filter(|atom| atom.local as usize == local && !atom.holds)
            .map(|atom| atom.test)
            .collect();
        for test in ruled {
            left.retain(|&value| match value {
                Value::Case(member) => {
                    let case = self.declarations.members[member as usize].name;
                    test >> 32 != 2 || !self.ends_in(test as u32, case)
                }
                Value::Class(one) => test >> 32 != 1 || !self.fits(one, test as u32),
                Value::Null => true,
            });
        }
    }

    /// Whether the name `tested`, written `Enum\Case`, is of the case `case`.
    fn ends_in(&self, tested: u32, case: u32) -> bool {
        self.text(tested).rsplit(|&byte| byte == b'\\').next() == Some(self.text(case))
    }

    /// Refuses a fixed text `pattern` tests a text against, spec section 24.
    pub(super) fn selected_by_text(&mut self, pattern: At, matched: At, held: TypeId) {
        match self.kind(pattern) {
            NodeKind::PatternMatchArm
            | NodeKind::PatternMatchPatternArm
            | NodeKind::Pattern
            | NodeKind::BinaryPattern => {
                for part in self.parts(pattern) {
                    self.selected_by_text(part, matched, held);
                }
            }
            NodeKind::LiteralString
            | NodeKind::CompositeString
            | NodeKind::PropertyAccess
            | NodeKind::ConstantAccess
                if self.types.without(held, NULL) == TEXT && self.fixed_by_itself(pattern) =>
            {
                self.selected(pattern, matched, Vec::new());
            }
            _ => {}
        }
    }

    /// Adds to `taken` each of `left` that `pattern` handles whatever else is true of the value.
    fn covers(&mut self, pattern: At, left: &[Value], taken: &mut Vec<Value>) {
        match self.kind(pattern) {
            NodeKind::Pattern => {
                for part in self.parts(pattern) {
                    self.covers(part, left, taken);
                }
            }
            NodeKind::BinaryPattern => {
                let parts = self.parts(pattern);
                if self.text(self.name(pattern)) != b"and" {
                    for part in parts {
                        self.covers(part, left, taken);
                    }
                }
            }
            NodeKind::Literal if self.text(self.name(pattern)) == b"null" => {
                taken.extend(left.iter().copied().filter(|&value| value == Value::Null));
            }
            NodeKind::PropertyAccess => {
                if let Some(&named) = self.parts(pattern).get(1) {
                    let case = self.name(named);
                    taken.extend(left.iter().copied().filter(|&value| {
                        matches!(value, Value::Case(member) if self.declarations.members[member as usize].name == case)
                    }));
                }
            }
            NodeKind::TypePattern => {
                let Some(hint) = self.child(pattern, NodeKind::Hint) else {
                    return;
                };
                // A case with values, as `Result.Ok(T value)`, is written as a type.
                if let Some(case) = self.case(hint) {
                    taken.extend(left.iter().copied().filter(|&value| {
                        matches!(value, Value::Case(member)
                            if self.ends_in(case, self.declarations.members[member as usize].name))
                    }));

                    return;
                }
                let wanted = self.hint(hint, self.class, self.member);
                for &value in left {
                    if let Value::Class(one) = value
                        && self.fits(one, wanted)
                    {
                        taken.push(value);
                    }
                }
            }
            _ => {}
        }
    }
}
