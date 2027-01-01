//! Which plain PHP files a program loads, whose functions a call by name can reach.

use mago_hash::HashSet;
use mago_syntax::cst::Node;

use super::Declared;

/// The places of the files a program never loads: each declares no class, is not one of `loaded`, and no `include` of
/// another file names it. A script a developer starts by hand is one.
pub(super) fn never(
    sources: &[(&str, &[u8])],
    loaded: &[&str],
    classes: &[Declared<'_>],
    included: &[Vec<u8>],
) -> HashSet<usize> {
    let unreached = |place: &usize| {
        let (file, _) = sources[*place];
        let name = file.rsplit('/').next().unwrap_or(file).as_bytes();

        !loaded.contains(&file)
            && !classes.iter().any(|class| class.unit == *place && !class.name.is_empty() && class.anonymous.is_none())
            && !included.iter().any(|written| written.ends_with(name))
    };

    (0..sources.len()).filter(unreached).collect()
}

/// Adds each string an `include` or a `require` writes in its path.
pub(super) fn included(node: Node<'_, '_>, inside: bool, found: &mut Vec<Vec<u8>>) {
    if inside
        && let Node::LiteralString(written) = node
        && let Some(value) = written.value
    {
        found.push(value.to_vec());
    }
    let inside = inside
        || matches!(
            node,
            Node::IncludeConstruct(_)
                | Node::IncludeOnceConstruct(_)
                | Node::RequireConstruct(_)
                | Node::RequireOnceConstruct(_)
        );
    node.visit_children(&mut |child| included(child, inside, found));
}
