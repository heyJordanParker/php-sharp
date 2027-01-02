//! `use Trait { ... }`: `insteadof`, and `as` with a new name or another visibility.
//!
//! A class that uses more than one trait, or adapts one, takes a copy of each trait's members with its adaptations
//! applied. A copy's full name ends in [`MARK`](super::guarded::MARK) and its place, so a name finds the trait itself.

use mago_allocator::Arena;
use mago_allocator::LocalArena;
use mago_span::HasSpan;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::Keyword;
use mago_syntax::cst::LocalIdentifier;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::Sequence;
use mago_syntax::cst::TraitUseAdaptation;
use mago_syntax::cst::TraitUseMethodReference;
use mago_syntax::cst::TraitUseSpecification;

use super::Declared;
use super::Unsupported;
use super::guarded::MARK;
use super::guarded::shown;

/// The members that one trait gives.
#[derive(Clone)]
struct Given<'program> {
    /// The trait's place among the declarations.
    from: usize,
    members: Vec<ClassLikeMember<'program>>,
}

/// Gives each class its traits' members as its `use` statements adapt them.
pub(super) fn adapt<'program>(
    arena: &'program LocalArena,
    classes: &mut Vec<Declared<'program>>,
) -> Result<(), Unsupported> {
    let mut done = vec![false; classes.len()];
    for at in 0..done.len() {
        adapt_one(arena, classes, &mut done, at)?;
    }

    Ok(())
}

/// Takes out each abstract method of a trait that another trait gives with a body.
fn settle_abstract(groups: &mut [Vec<Given<'_>>]) {
    let members = || groups.iter().flatten().flat_map(|held| &held.members);
    let written: Vec<Vec<u8>> = members()
        .filter_map(|member| match member {
            ClassLikeMember::Method(method) if matches!(method.body, MethodBody::Concrete(_)) => {
                Some(method.name.value.to_ascii_lowercase())
            }
            _ => None,
        })
        .collect();
    for held in groups.iter_mut().flatten() {
        held.members.retain(|member| match member {
            ClassLikeMember::Method(method) => {
                matches!(method.body, MethodBody::Concrete(_))
                    || !written.contains(&method.name.value.to_ascii_lowercase())
            }
            _ => true,
        });
    }
}

fn adapt_one<'program>(
    arena: &'program LocalArena,
    classes: &mut Vec<Declared<'program>>,
    done: &mut [bool],
    at: usize,
) -> Result<(), Unsupported> {
    if std::mem::replace(&mut done[at], true) {
        return Ok(());
    }
    let used: Vec<usize> = classes[at].traits.iter().filter_map(|name| declared(classes, name)).collect();
    for &used in &used {
        adapt_one(arena, classes, done, used)?;
    }
    let adaptations = adaptations(classes[at].members);
    // One trait with no adaptation is read where it is, as is a trait a text takes from the program.
    if used.len() != classes[at].traits.len() || (used.len() < 2 && adaptations.is_empty()) {
        return Ok(());
    }
    let groups: Vec<Vec<Given<'program>>> = used.iter().map(|&used| given(classes, used)).collect();
    let mut adapted = groups.clone();
    let group_of = |written: &[u8]| used.iter().position(|&used| ends_with_name(classes[used].full, written));
    for adaptation in adaptations {
        match adaptation {
            TraitUseAdaptation::Precedence(picked) => {
                let method = picked.method_reference.method_name.value;
                for left in picked.trait_names.iter() {
                    let group = group_of(left.value()).and_then(|group| adapted.get_mut(group));
                    for held in group.into_iter().flatten() {
                        held.members.retain(|member| !is_method(member, method));
                    }
                }
            }
            TraitUseAdaptation::Alias(alias) => {
                let (of, method) = match &alias.method_reference {
                    TraitUseMethodReference::Identifier(method) => (None, method.value),
                    TraitUseMethodReference::Absolute(written) => {
                        (group_of(written.trait_name.value()), written.method_name.value)
                    }
                };
                let Some((group, place, found)) = original(&groups, of, method) else {
                    continue;
                };
                let mut copy = found.clone();
                if let Some(visibility) = &alias.modifier {
                    copy.modifiers = seen_as(arena, &copy, visibility);
                }
                let members = &mut adapted[group][place].members;
                if let Some(name) = &alias.alias {
                    // It keeps the place of the name its trait writes, which `__FUNCTION__` gives.
                    copy.name = LocalIdentifier { span: found.name.span, value: name.value };
                    members.push(ClassLikeMember::Method(copy));
                } else {
                    for member in members.iter_mut().filter(|member| is_method(member, method)) {
                        *member = ClassLikeMember::Method(copy.clone());
                    }
                }
            }
        }
    }
    settle_abstract(&mut adapted);
    collides(classes, at, &adapted)?;
    let mut traits = Vec::new();
    for held in adapted.into_iter().flatten() {
        let place = classes.len();
        let mut copy = classes[held.from].clone();
        let mut full = shown(copy.full).to_vec();
        full.push(MARK);
        full.extend_from_slice(place.to_string().as_bytes());
        let full: &'program [u8] = arena.alloc_slice_copy(&full);
        copy.full = full;
        copy.members = arena.alloc_slice_clone(&held.members);
        copy.traits = Vec::new();
        classes.push(copy);
        traits.push(full);
    }
    classes[at].traits = traits;

    Ok(())
}

fn adaptations<'program>(
    members: &'program [ClassLikeMember<'program>],
) -> Vec<&'program TraitUseAdaptation<'program>> {
    let written = |member: &'program ClassLikeMember<'program>| match member {
        ClassLikeMember::TraitUse(used) => match &used.specification {
            TraitUseSpecification::Concrete(specification) => Some(specification.adaptations.iter()),
            TraitUseSpecification::Abstract(_) => None,
        },
        _ => None,
    };

    members.iter().filter_map(written).flatten().collect()
}

/// The first of the traits' methods of the name, among all of them or those of one.
fn original<'given, 'program>(
    groups: &'given [Vec<Given<'program>>],
    of: Option<usize>,
    name: &[u8],
) -> Option<(usize, usize, &'given Method<'program>)> {
    let wanted = groups.iter().enumerate().filter(|(group, _)| of.is_none_or(|of| of == *group));
    let held = wanted.flat_map(|(group, held)| held.iter().enumerate().map(move |(place, held)| (group, place, held)));
    let mut methods = held.flat_map(|(group, place, held)| {
        held.members.iter().filter_map(move |member| match member {
            ClassLikeMember::Method(method) => Some((group, place, method)),
            _ => None,
        })
    });

    methods.find(|(_, _, method)| method.name.value.eq_ignore_ascii_case(name))
}

fn declared(classes: &[Declared<'_>], name: &[u8]) -> Option<usize> {
    classes.iter().position(|held| held.full.eq_ignore_ascii_case(name))
}

/// Whether the trait's full name is the written one, or ends in it.
fn ends_with_name(full: &[u8], written: &[u8]) -> bool {
    let written = written.strip_prefix(b"\\").unwrap_or(written);
    let start = full.len().checked_sub(written.len());

    start.is_some_and(|start| full[start..].eq_ignore_ascii_case(written) && (start == 0 || full[start - 1] == b'\\'))
}

/// What the trait gives: the members of the traits it uses, less the methods it declares itself, and then its own.
fn given<'program>(classes: &[Declared<'program>], at: usize) -> Vec<Given<'program>> {
    let held = &classes[at];
    let below = held.traits.iter().filter_map(|name| declared(classes, name));
    let mut found: Vec<Given<'program>> = below.flat_map(|used| given(classes, used)).collect();
    for below in &mut found {
        below.members.retain(|member| match member {
            ClassLikeMember::Method(method) => !held.members.iter().any(|own| is_method(own, method.name.value)),
            _ => true,
        });
    }
    found.push(Given { from: at, members: held.members.to_vec() });

    found
}

fn is_method(member: &ClassLikeMember<'_>, name: &[u8]) -> bool {
    matches!(member, ClassLikeMember::Method(method) if method.name.value.eq_ignore_ascii_case(name))
}

/// The method's modifiers, with the visibility `as` gives in place of its own. It takes the old one's place, so the
/// method still spans its own text.
fn seen_as<'program>(
    arena: &'program LocalArena,
    method: &Method<'program>,
    visibility: &Modifier<'program>,
) -> Sequence<'program, Modifier<'program>> {
    let replaced = |modifier: &Modifier<'_>| {
        matches!(modifier, Modifier::Public(_) | Modifier::Protected(_) | Modifier::Private(_))
    };
    let mut modifiers: Vec<Modifier<'program>> = method.modifiers.iter().cloned().collect();
    let place = modifiers.iter().position(replaced);
    let span = place
        .and_then(|at| modifiers.get(at))
        .map_or_else(|| method.function.map_or(method.name.span, |keyword| keyword.span), HasSpan::span);
    let at_the_place = |keyword: &Keyword<'program>| Keyword { span, value: keyword.value };
    let given = match visibility {
        Modifier::Public(keyword) => Modifier::Public(at_the_place(keyword)),
        Modifier::Protected(keyword) => Modifier::Protected(at_the_place(keyword)),
        Modifier::Private(keyword) => Modifier::Private(at_the_place(keyword)),
        other => other.clone(),
    };
    match place {
        Some(at) => modifiers[at] = given,
        None => modifiers.push(given),
    }

    Sequence { nodes: arena.alloc_slice_clone(&modifiers) }
}

/// PHP's fatal error where two traits give one method, and neither `insteadof` nor the class settles which.
fn collides(classes: &[Declared<'_>], at: usize, adapted: &[Vec<Given<'_>>]) -> Result<(), Unsupported> {
    let class = &classes[at];
    let mut found: Vec<(&[u8], usize)> = Vec::new();
    for given in adapted.iter().flatten() {
        for member in &given.members {
            let ClassLikeMember::Method(method) = member else {
                continue;
            };
            let name = method.name.value;
            if method.is_abstract() || class.members.iter().any(|own| is_method(own, name)) {
                continue;
            }
            let first = found.iter().find(|(held, from)| *from != given.from && held.eq_ignore_ascii_case(name));
            if let Some(&(_, first)) = first {
                let said = |bytes: &[u8]| String::from_utf8_lossy(shown(bytes)).into_owned();
                let (name, class_name) = (said(name), said(class.full));
                let (second, first) = (said(classes[given.from].full), said(classes[first].full));
                let message = format!(
                    "Trait method {second}::{name} has not been applied as {class_name}::{name}, because of collision \
                     with {first}::{name}"
                );

                // The build ends here, so the message is kept for it.
                return Err(Unsupported {
                    file: class.file.to_owned(),
                    offset: member.span().start.offset,
                    construct: message.leak(),
                });
            }
            found.push((name, given.from));
        }
    }

    Ok(())
}
