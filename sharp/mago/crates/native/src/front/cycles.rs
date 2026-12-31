//! Which classes take part in the cycle collector: those whose objects can hold, through what they hold, one of their
//! own.
//!
//! The last write that closes a cycle gives an object one that already leads back to it. A constructor's own writes come
//! before anything holds its object, so a cycle takes a field that is written later, or a constructor that hands `this`
//! out. A tree whose nodes take their children as they are made is counted alone, and so is one whose nodes are given new
//! ones later, as [`super::fresh`] finds.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use super::Concrete;
use super::Instance;
use super::fresh::Harmless;
use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Node;
use crate::walk::each_in;

/// What the objects of one field can be of.
#[derive(Debug, Clone, Default)]
pub(super) struct Reach {
    classes: Vec<usize>,
    /// Any class of the program, as what a function value captured is.
    program: bool,
    /// Any object, one of the runtime's included, whose own code changes what it holds.
    any: bool,
}

/// What the field of the type can hold. `made` gives the classes an object of a type can be of.
pub(super) fn reach(field: &Concrete, made: impl Fn(&Instance) -> Vec<usize>) -> Reach {
    let mut reach = Reach::default();
    let mut pending = vec![field];
    while let Some(kind) = pending.pop() {
        match kind {
            Concrete::Object(instance) => {
                let classes = made(instance);
                // The library's own classes and interfaces, as `Throwable`, have objects that no class of the program made.
                reach.program |= classes.is_empty();
                reach.classes.extend(classes);
            }
            Concrete::Tuple(elements) => pending.extend(elements),
            Concrete::List(inner) | Concrete::Nullable(inner) | Concrete::Set(inner) => pending.push(inner),
            Concrete::Map(key, value) => pending.extend([key.as_ref(), value.as_ref()]),
            Concrete::Function(..) => reach.program = true,
            Concrete::Async(_) | Concrete::Iterable(_) => reach.any = true,
            Concrete::Value(kind) => {
                let kind = reach_of(*kind);
                reach.program |= kind.program;
                reach.any |= kind.any;
            }
        }
    }

    reach
}

/// What a field of a class the compiler makes can hold, such as what a lambda captured.
fn reach_of(kind: Type) -> Reach {
    let any = matches!(kind, Type::Mixed | Type::Array | Type::Async);

    Reach { classes: Vec::new(), program: kind.may_hold_objects() && !any, any }
}

/// Whether each class can reach itself. `reaches` gives what each field of the first classes can hold, and the types of
/// their fields say it for the rest. A class that is not `made` has no objects.
pub(super) fn taking_part(reaches: &[Vec<Reach>], classes: &[Class], made: &[bool], written: &Changed) -> Vec<bool> {
    // The classes, then any class of the program, then any object.
    let (program, any) = (classes.len(), classes.len() + 1);
    let mut edges: Vec<Vec<(usize, bool)>> = classes
        .iter()
        .enumerate()
        .map(|(class, layout)| {
            let own = reaches.get(class);
            let mut edges = Vec::new();
            if !made[class] {
                return edges;
            }
            for (field, kind) in layout.fields.iter().enumerate() {
                let reach = own.and_then(|own| own.get(field).cloned()).unwrap_or_else(|| reach_of(*kind));
                let changes = written.field(class, field);
                edges.extend(reach.classes.iter().map(|&to| (to, changes)));
                edges.extend(reach.program.then_some((program, changes)));
                edges.extend(reach.any.then_some((any, changes)));
            }
            // The exception it was caused by, which it is given as it is made, is of any class, one of the library's too,
            // which holds one in turn.
            if layout.exception.is_some() {
                let thrown = classes.iter().enumerate().filter(|(_, class)| class.exception.is_some());
                edges.extend(thrown.map(|(to, _)| (to, false)));
            }

            edges
        })
        .collect();
    edges.push((0..classes.len()).map(|class| (class, false)).collect());
    edges.push((0..=classes.len()).map(|class| (class, true)).collect());

    let gets_to: Vec<Vec<bool>> = (0..edges.len()).map(|from| from_one(&edges, from)).collect();
    // Two nodes that reach each other are on a cycle, and one of its edges has to be written last.
    let closes: Vec<usize> = (0..edges.len())
        .filter(|&from| edges[from].iter().any(|&(to, changes)| changes && gets_to[to][from]))
        .collect();

    (0..classes.len()).map(|class| closes.iter().any(|&on| gets_to[class][on] && gets_to[on][class])).collect()
}

/// The statics of a class: the class that holds them, the function that gives them their first values, and what each can
/// hold.
#[derive(Debug, Clone)]
pub(super) struct Statics {
    pub class: ClassId,
    pub function: FunctionId,
    pub reaches: Vec<Reach>,
}

/// The statics that nothing changes once they have their first values, and nothing they lead to either.
pub(super) fn unchanging<'statics>(
    statics: &'statics [Statics],
    reaches: &[Vec<Reach>],
    classes: &[Class],
    functions: &[Function],
    written: &Changed,
) -> Vec<&'statics Statics> {
    let mut changing: BTreeSet<usize> = BTreeSet::new();
    let own: BTreeMap<usize, usize> = statics.iter().map(|held| (held.class.0, held.function.0)).collect();
    for (id, function) in functions.iter().enumerate() {
        each_in(&function.body, &mut |node| {
            let class = match node {
                Node::Expression(Expression::SetField(_, class, ..) | Expression::Initialize(_, class, _)) => class.0,
                _ => match place_of(node) {
                    Some((_, class, _)) => class,
                    None => return,
                },
            };
            if own.get(&class).is_some_and(|&function| function != id) {
                changing.insert(class);
            }
        });
    }
    let keeps = |held: &Statics| {
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        let mut pending: Vec<&Reach> = held.reaches.iter().collect();
        while let Some(reach) = pending.pop() {
            if reach.program || reach.any {
                return false;
            }
            for &class in &reach.classes {
                if !seen.insert(class) {
                    continue;
                }
                let (layout, Some(fields)) = (&classes[class], reaches.get(class)) else {
                    return false;
                };
                let changes = written.fields.range((class, 0)..(class + 1, 0)).next().is_some();
                if changes || layout.destructs || layout.numbered || layout.exception.is_some() {
                    return false;
                }
                pending.extend(fields);
            }
        }

        true
    };

    statics.iter().filter(|held| !changing.contains(&held.class.0) && keeps(held)).collect()
}

/// The nodes a run along the edges gets to, `from` itself among them.
fn from_one(edges: &[Vec<(usize, bool)>], from: usize) -> Vec<bool> {
    let mut seen = vec![false; edges.len()];
    seen[from] = true;
    let mut pending = vec![from];
    while let Some(at) = pending.pop() {
        for &(to, _) in &edges[at] {
            if !std::mem::replace(&mut seen[to], true) {
                pending.push(to);
            }
        }
    }

    seen
}

/// The fields code writes once something else can hold their object.
pub(super) struct Changed {
    fields: BTreeSet<(usize, usize)>,
    /// Those of them a write can close a cycle at.
    closing: BTreeSet<(usize, usize)>,
    /// The classes a constructor hands `this` of out.
    classes: BTreeSet<usize>,
}

impl Changed {
    pub(super) fn of(classes: &[Class], functions: &[Function]) -> Self {
        let mut made = Vec::new();
        let mut constructors: BTreeSet<usize> = BTreeSet::new();
        for function in functions {
            each_in(&function.body, &mut |node| {
                if let Node::Expression(Expression::New(class, constructor, _)) = node {
                    made.push((class.0, constructor.0));
                    constructors.insert(constructor.0);
                }
            });
        }
        // A constructor calls the one above it on the same object.
        let mut pending: Vec<usize> = constructors.iter().copied().collect();
        while let Some(constructor) = pending.pop() {
            each_in(&functions[constructor].body, &mut |node| {
                if let Node::Expression(Expression::Call(called, arguments)) = node
                    && arguments.first() == Some(&THIS)
                    && functions[called.0].name.ends_with(CONSTRUCTOR)
                    && constructors.insert(called.0)
                {
                    pending.push(called.0);
                }
            });
        }
        let mut leaks: BTreeSet<usize> =
            constructors.iter().copied().filter(|&id| leaks(&functions[id], functions, &constructors)).collect();
        loop {
            let more: Vec<usize> = constructors
                .iter()
                .copied()
                .filter(|id| !leaks.contains(id) && calls_one_of(&functions[*id], &leaks))
                .collect();
            if more.is_empty() {
                break;
            }
            leaks.extend(more);
        }
        let harmless = Harmless::of(classes, functions, &leaks);
        let (mut fields, mut closing) = (BTreeSet::new(), BTreeSet::new());
        for (id, function) in functions.iter().enumerate() {
            let constructs = constructors.contains(&id);
            each_in(&function.body, &mut |node| {
                let own = |object: &Expression| constructs && *object == THIS;
                let mut written = Vec::new();
                match node {
                    Node::Expression(Expression::SetField(object, class, field, _)) if !own(object) => {
                        written.push((class.0, *field));
                    }
                    Node::Expression(Expression::Initialize(object, class, values))
                        if !own(object) && !is_new(object) =>
                    {
                        written.extend(values.iter().map(|(field, _)| (class.0, *field)));
                    }
                    _ => {
                        if let Some((object, class, field)) = place_of(node)
                            && !own(object)
                        {
                            written.push((class, field));
                        }
                    }
                }
                if !harmless.has(node) && !takes_out(node) {
                    closing.extend(&written);
                }
                fields.extend(written);
            });
        }
        // Code names a field by the class it knows its object as.
        let related = |one: usize, other: usize| {
            let (one, other) = (&classes[one], &classes[other]);
            one.name == other.name || one.above.contains(&other.name) || other.above.contains(&one.name)
        };
        let [fields, closing] = [fields, closing].map(|written| {
            let named = |&(class, field): &(usize, usize)| {
                (0..classes.len()).filter(move |&other| related(class, other)).map(move |other| (other, field))
            };

            written.iter().flat_map(named).collect()
        });
        let classes = made.into_iter().filter(|(_, constructor)| leaks.contains(constructor)).map(|(class, _)| class);

        Self { fields, closing, classes: classes.collect() }
    }

    fn field(&self, class: usize, field: usize) -> bool {
        self.classes.contains(&class) || self.closing.contains(&(class, field))
    }
}

/// The object a constructor makes.
pub(super) const THIS: Expression = Expression::Local(Local(0));

/// How the name of each constructor's function ends.
const CONSTRUCTOR: &[u8] = b"::__construct";

/// Whether the expression gives an object nothing else holds yet.
fn is_new(object: &Expression) -> bool {
    match object {
        Expression::Allocate(_) | Expression::New(..) | Expression::Copy(..) => true,
        Expression::Initialize(object, ..) | Expression::Then(_, object) | Expression::At(_, object) => is_new(object),
        _ => false,
    }
}

/// Whether the node only takes a value out of where it is held.
const fn takes_out(node: Node<'_>) -> bool {
    matches!(
        node,
        Node::Expression(Expression::Remove(..) | Expression::Take(..)) | Node::Statement(Statement::Clear(..))
    )
}

/// The object, the class and the index of the field whose value the node changes where it is held.
fn place_of(node: Node<'_>) -> Option<(&Expression, usize, usize)> {
    let mut place = match node {
        Node::Expression(
            Expression::Mutate(_, place, ..)
            | Expression::Put(place, ..)
            | Expression::Remove(place, ..)
            | Expression::Take(place, ..)
            | Expression::SetElement(place, ..),
        ) => place.as_ref(),
        Node::Statement(
            Statement::Clear(place, _)
            | Statement::Append(place, _)
            | Statement::ArraySet(place, ..)
            | Statement::ArrayPush(place, _)
            | Statement::ArrayIncrement(place, _),
        ) => place,
        _ => return None,
    };
    loop {
        match place {
            Place::Element(outer, _) => place = outer,
            Place::Field(object, class, field) => return Some((object, class.0, *field)),
            Place::Local(_) => return None,
        }
    }
}

/// Whether the constructor does more with its object than read and write its fields, and call the constructor above it.
fn leaks(constructor: &Function, functions: &[Function], constructors: &BTreeSet<usize>) -> bool {
    let (mut named, mut known) = (0, 0);
    each_in(&constructor.body, &mut |node| {
        if let Node::Expression(expression) = node {
            named += usize::from(*expression == THIS);
        }
        known += usize::from(match node {
            Node::Expression(
                Expression::Field(object, ..) | Expression::IsWritten(object, ..) | Expression::SetField(object, ..),
            ) => **object == THIS,
            Node::Expression(Expression::Call(called, arguments)) => {
                arguments.first() == Some(&THIS)
                    && constructors.contains(&called.0)
                    && functions[called.0].name.ends_with(CONSTRUCTOR)
            }
            Node::Statement(Statement::Return(Some(object)) | Statement::Evaluate(object)) => *object == THIS,
            _ => place_of(node).is_some_and(|(object, ..)| *object == THIS),
        });
    });
    // A coroutine or a lambda keeps what it was given, and a constructor is neither.
    named != known || constructor.asynchronous || constructor.yields.is_some()
}

fn calls_one_of(function: &Function, found: &BTreeSet<usize>) -> bool {
    let mut calls = false;
    each_in(&function.body, &mut |node| {
        if let Node::Expression(Expression::Call(called, arguments)) = node {
            calls |= arguments.first() == Some(&THIS) && found.contains(&called.0);
        }
    });

    calls
}
