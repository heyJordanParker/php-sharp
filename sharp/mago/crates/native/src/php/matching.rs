//! `match` in a text: the subject once, then each arm's conditions in order until one is identical to it.

use mago_syntax::cst::Match;
use mago_syntax::cst::MatchArm;

use super::Body;
use super::Front;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

impl Front<'_> {
    pub(super) fn matched(&mut self, body: &mut Body, matched: &Match<'_>) -> Result<mir::Expression, Unsupported> {
        let subject = self.value_of(body, matched.expression, Type::Mixed)?;
        let held = body.temporary((Type::Mixed, None));
        let read = || (mir::Expression::Local(held), Type::Mixed);
        let mut arms = Vec::new();
        let mut otherwise = None;
        // What an arm assigns is assigned only where it runs.
        let before = body.set.clone();
        for arm in matched.arms.iter() {
            match arm {
                MatchArm::Default(arm) => otherwise = Some(self.value_of(body, arm.expression, Type::Mixed)?),
                MatchArm::Expression(arm) => {
                    let mut holds: Option<mir::Expression> = None;
                    for condition in arm.conditions.iter() {
                        let value = self.value(body, condition)?;
                        let same = self.mixed(condition, super::MixedOperator::Identical, read(), value)?.0;
                        let same = mir::Expression::Cast(Type::Bool, Box::new(same));
                        holds = Some(match holds {
                            Some(held) => mir::Expression::Or(Box::new(held), Box::new(same)),
                            None => same,
                        });
                    }
                    if let Some(holds) = holds {
                        arms.push((holds, self.value_of(body, arm.expression, Type::Mixed)?));
                    }
                }
            }
        }
        body.set = before;
        let mut chosen =
            otherwise.unwrap_or_else(|| mir::Expression::Runtime("sharp_unhandled_match", Type::Mixed, vec![read().0]));
        for (holds, value) in arms.into_iter().rev() {
            chosen = mir::Expression::Conditional(Box::new(holds), Box::new(value), Box::new(chosen));
        }
        let before = vec![mir::Statement::Set(held, subject)];

        Ok(mir::Expression::Around(before, Box::new(chosen), Vec::new()))
    }
}
