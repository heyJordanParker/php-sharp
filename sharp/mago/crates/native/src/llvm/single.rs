//! Makes one object of each function that holds nothing, as long as the program lives.
//!
//! `windows.map((window) => window.sumOf((value) => value))` writes a function inside a function, so each window made an
//! object of the inner one and let it go again. A function that holds nothing is the same each time, so it is one object
//! that stands in the program, as an enum's case is.

use crate::mir::Expression;
use crate::mir::Program;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_single(mut program: Program) -> Program {
    let holds_nothing: Vec<bool> = program
        .classes
        .iter()
        .map(|class| class.name == b"lambda" && class.fields.is_empty() && !class.numbered && class.cases.is_empty())
        .collect();
    let mut singles = Singles { made: vec![false; holds_nothing.len()], holds_nothing };
    for function in &mut program.functions {
        walk::statements(&mut function.body, &mut singles);
    }
    for (class, _) in program.classes.iter_mut().zip(&singles.made).filter(|(_, made)| **made) {
        class.cases.push(Vec::new());
    }

    program
}

struct Singles {
    holds_nothing: Vec<bool>,
    /// The classes that the program names the one object of.
    made: Vec<bool>,
}

impl Change for Singles {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let Expression::Initialize(object, class, _) = found else {
            return false;
        };
        let class = *class;
        if !self.holds_nothing[class.0] || !matches!(**object, Expression::Allocate(_)) {
            return false;
        }
        self.made[class.0] = true;
        *found = Expression::Case(class, 0);

        true
    }
}
