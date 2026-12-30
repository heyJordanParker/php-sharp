//! Which classes take part in the cycle collector: those whose objects can hold, through what they hold, one of their
//! own.

use super::Concrete;
use super::Instance;
use crate::mir::ClassId;
use crate::mir::Type;

/// The classes the objects a field holds can be of, each with the field's index.
type Leads = Vec<(usize, ClassId)>;

/// Whether each class can reach itself, and what its fields lead to, unless it can reach a function value. `holds`
/// gives the types of each class's fields, and `made` the classes an object of a type can be of. A function value can
/// have captured any object, so a class that reaches one takes part too.
pub(super) fn reaching_themselves(
    holds: &[Vec<Concrete>],
    made: impl Fn(&Instance) -> Vec<usize>,
) -> Vec<(bool, Option<Leads>)> {
    let mut edges = Vec::with_capacity(holds.len());
    for fields in holds {
        let (mut held, mut function) = (Vec::new(), false);
        let mut pending: Vec<(usize, &Concrete)> = fields.iter().enumerate().collect();
        while let Some((field, kind)) = pending.pop() {
            match kind {
                Concrete::Object(instance) => {
                    held.extend(made(instance).into_iter().map(|class| (field, ClassId(class))));
                }
                Concrete::Tuple(elements) => pending.extend(elements.iter().map(|element| (field, element))),
                Concrete::List(inner) | Concrete::Nullable(inner) => pending.push((field, inner)),
                // A `Map` counts its values only, and a `Set` none of its elements.
                Concrete::Map(_, value) => pending.push((field, value)),
                // A function value can have captured any object, and an `Async`, an `Iterable` and a value of any type
                // can hold any.
                Concrete::Function(..)
                | Concrete::Async(_)
                | Concrete::Iterable(_)
                | Concrete::Value(Type::Mixed | Type::Object) => {
                    function = true;
                }
                Concrete::Value(_) | Concrete::Set(_) => {}
            }
        }
        edges.push((held, function));
    }

    (0..edges.len())
        .map(|class| {
            let mut seen = vec![false; edges.len()];
            let mut pending = vec![class];
            let mut comes_back = false;
            while let Some(from) = pending.pop() {
                let (held, function) = &edges[from];
                if *function {
                    return (true, None);
                }
                for (_, to) in held {
                    comes_back |= to.0 == class;
                    if !std::mem::replace(&mut seen[to.0], true) {
                        pending.push(to.0);
                    }
                }
            }

            (comes_back, Some(edges[class].0.clone()))
        })
        .collect()
}

/// Whether a class the compiler makes for a lambda or a shared local, whose fields have these types, can be part of a
/// cycle.
pub(super) fn holds_objects(fields: &[Type]) -> bool {
    fields.iter().copied().any(Type::may_hold_objects)
}
