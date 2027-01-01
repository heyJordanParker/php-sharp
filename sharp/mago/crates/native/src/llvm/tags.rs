//! How many cases each enum with data has, so LLVM knows that a `match` of all of them leaves none out.

use mago_hash::HashMap;

use crate::mir::CaseValue;
use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Program;
use crate::walk::Node;
use crate::walk::each_in;

/// The field of a case's object that holds which case it is.
const TAG: usize = 0;

/// The number that each case of an enum is below, by the class of the case.
pub(super) struct Tags(HashMap<usize, u64>);

impl Tags {
    /// What each object of a case holds from the start, or is given, says how far the numbers go.
    pub(super) fn of(program: &Program) -> Self {
        let mut ends: HashMap<usize, Option<u64>> = HashMap::default();
        let case_of = |class: &ClassId| program.classes.get(class.0).and_then(|class: &Class| class.case_of);
        let mut write = |class: &ClassId, value: &Expression| {
            let Some(case_of) = case_of(class) else {
                return;
            };
            let end = match value {
                Expression::Int(tag) => u64::try_from(*tag).ok().map(|tag| tag + 1),
                _ => None,
            };
            let known = ends.entry(case_of).or_insert(Some(0));
            *known = known.zip(end).map(|(known, end)| known.max(end));
        };
        // A case with no data is one object for good.
        for (class, held) in program.classes.iter().enumerate() {
            for case in &held.cases {
                let tag = match case.get(TAG) {
                    Some(CaseValue::Int(tag)) => Expression::Int(*tag),
                    _ => Expression::Int(-1),
                };
                write(&ClassId(class), &tag);
            }
        }
        for function in &program.functions {
            each_in(&function.body, &mut |node| match node {
                Node::Expression(Expression::SetField(_, class, TAG, value)) => write(class, value),
                Node::Expression(Expression::Initialize(_, class, values)) => {
                    values.iter().filter(|(index, _)| *index == TAG).for_each(|(_, value)| write(class, value));
                }
                _ => {}
            });
        }
        let ended = |(class, held): (usize, &Class)| Some((class, ends.get(&held.case_of?).copied()??));

        Self(program.classes.iter().enumerate().filter_map(ended).collect())
    }

    /// The number that what the field holds is below, where it says which case the object is.
    pub(super) fn end(&self, class: ClassId, index: usize) -> Option<u64> {
        if index == TAG { self.0.get(&class.0).copied() } else { None }
    }
}
