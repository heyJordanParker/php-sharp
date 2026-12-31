//! The list literals a function keeps on its stack: those of a local that only reads them.
//!
//! Such as the `[left, right]` that a loop goes over. No other holder ever sees the list, so it takes no memory of the
//! heap, and LLVM knows its length and each element.

use mago_hash::HashMap;
use mago_hash::HashSet;

use super::borrow::changed_by;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Node;
use crate::walk::each_in;

/// The most elements one has.
const MOST: usize = 64;

/// How a function uses a local that holds a list.
#[derive(Default)]
struct Use {
    /// The literals it is given.
    given: Vec<*const Expression>,
    /// How often it changes, is named, and is read for its length or an element alone.
    changes: usize,
    named: usize,
    read: usize,
}

/// Each literal of the function that stands on its stack.
pub(super) fn stacked(function: &Function) -> HashSet<*const Expression> {
    if function.asynchronous || function.yields.is_some() {
        return HashSet::default();
    }
    let mut uses: HashMap<Local, Use> = HashMap::default();
    each_in(&function.body, &mut |node| {
        if let Node::Expression(Expression::Local(local)) = node {
            uses.entry(*local).or_default().named += 1;
        }
        if let Node::Expression(Expression::Index(list, ..) | Expression::Find(list, ..) | Expression::Count(list)) =
            node
            && let Expression::Local(local) = bare(list)
        {
            uses.entry(*local).or_default().read += 1;
        }
        if let Node::Statement(Statement::Set(local, value)) = node
            && let list @ Expression::List(element, values) = bare(value)
            && (1..=MOST).contains(&values.len())
            && holds_nothing(*element, values)
        {
            uses.entry(*local).or_default().given.push(std::ptr::from_ref(list));
        }
        changed_by(node, &mut |local| uses.entry(local).or_default().changes += 1);
    });

    uses.into_iter()
        .filter(|(local, found)| {
            local.0 >= function.parameters && found.changes == found.given.len() && found.named == found.read
        })
        .flat_map(|(_, found)| found.given)
        .collect()
}

/// Whether the list holds nothing it has to let go of.
fn holds_nothing(element: Element, values: &[Expression]) -> bool {
    match element {
        Element::Word | Element::Maybe | Element::Byte | Element::Small(_) => true,
        Element::Flat(flat) => !Type::Struct(flat).is_counted(),
        Element::Counted => values.iter().all(|value| matches!(bare(value), Expression::Text(_))),
        Element::Mixed => false,
    }
}

fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}
