//! Gives a field that starts with no elements the one empty `List` that lasts as long as the program.
//!
//! `private List<Node> children = [];` made a list for each node, and most nodes of a tree never have a child. Code that
//! adds to a list with another holder copies it first, so the first child makes the list. A field that alone holds its
//! list keeps one of its own, as the code that writes it asks nothing of other holders.

use super::borrow::without_site;
use super::families;
use super::settled;
use super::settled::Settled;
use crate::mir::Expression;
use crate::mir::Program;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_hollow(mut program: Program) -> Program {
    let settled = settled::settled(&program);
    let families = families(&program.classes);
    for (function, makes) in program.functions.iter_mut().zip(&settled.makes) {
        if *makes {
            walk::statements(&mut function.body, &mut Hollow { settled: &settled, families: &families });
        }
    }

    program
}

struct Hollow<'program> {
    settled: &'program Settled,
    families: &'program [usize],
}

impl Change for Hollow<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        if let Expression::SetField(_, class, index, value) = found
            && let Expression::List(element, values) = without_site(value)
            && values.is_empty()
            && !self.settled.field(self.families[class.0], *index).is_own
        {
            **value = Expression::Fixed(*element, Vec::new());
        }

        false
    }
}
