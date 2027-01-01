//! Which classes take part in the cycle collector: those whose objects can hold, through what they hold, one of their
//! own.

use super::Concrete;
use super::Instance;
use crate::mir::Type;

/// Whether each class can reach itself. `holds` gives the types of each class's fields, and `made` the classes an object
/// of a type can be of. A function value can have captured any object, so a class that reaches one takes part too.
pub(super) fn reaching_themselves<'made>(
    holds: &[Vec<Concrete>],
    made: impl Fn(&Instance) -> &'made [usize],
) -> Vec<bool> {
    let mut edges = Vec::with_capacity(holds.len());
    for fields in holds {
        let (mut held, mut function) = (Vec::new(), false);
        let mut pending: Vec<&Concrete> = fields.iter().collect();
        while let Some(kind) = pending.pop() {
            match kind {
                Concrete::Object(instance) => held.extend(made(instance)),
                Concrete::Either(parts) => pending.extend(parts),
                Concrete::Both(instances) => instances.iter().for_each(|instance| held.extend(made(instance))),
                Concrete::Tuple(elements) => pending.extend(elements),
                Concrete::List(inner) | Concrete::Nullable(inner) => pending.push(inner),
                // A `Map` counts its values only, and a `Set` none of its elements.
                Concrete::Map(_, value) => pending.push(value),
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
            while let Some(from) = pending.pop() {
                let (held, function) = &edges[from];
                if *function {
                    return true;
                }
                for &to in held {
                    if to == class {
                        return true;
                    }
                    if !std::mem::replace(&mut seen[to], true) {
                        pending.push(to);
                    }
                }
            }

            false
        })
        .collect()
}

/// Whether a class the compiler makes for a lambda or a shared local, whose fields have these types, can be part of a
/// cycle.
pub(super) fn holds_objects(fields: &[Type]) -> bool {
    fields.iter().copied().any(Type::may_hold_objects)
}
