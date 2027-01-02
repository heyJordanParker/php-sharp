//! The boxes that a table needs and the page left out: a cell around what stands in a row, a row around cells, and a
//! table around rows and cells that stand in none.

use style::selector_parser::PseudoElement;
use style::values::computed::Display;
use style::values::specified::box_::{DisplayInside, DisplayOutside};
use thin_vec::ThinVec;

use super::construct::make_anonymous;
use crate::node::NodeKind;
use crate::{BaseDocument, NodeId};

/// Whether a box is at home in a table, in a group of rows, or in a row.
type IsAtHome = fn(Display) -> bool;

pub(super) fn is_at_home_in_table(display: Display) -> bool {
    display.outside() == DisplayOutside::TableCaption
        || is_at_home_in_group(display)
        || matches!(
            display.inside(),
            DisplayInside::TableRowGroup
                | DisplayInside::TableHeaderGroup
                | DisplayInside::TableFooterGroup
                | DisplayInside::TableColumn
                | DisplayInside::TableColumnGroup
        )
}

pub(super) fn is_at_home_in_group(display: Display) -> bool {
    display.inside() == DisplayInside::TableRow
}

pub(super) fn is_at_home_in_row(display: Display) -> bool {
    display.inside() == DisplayInside::TableCell
}

/// Whether a box is a part of a table, which needs a table around it.
pub(super) fn is_part(display: Display) -> bool {
    display.outside() == DisplayOutside::InternalTable || display.outside() == DisplayOutside::TableCaption
}

/// What a child is for the box around it.
enum Child {
    /// It has no box here.
    Nothing,
    /// White space, which counts only between other content.
    Space,
    /// It stands where it is.
    Home,
    Stray,
}

fn child_of(doc: &BaseDocument, id: NodeId, is_home: IsAtHome) -> Child {
    let node = &doc.nodes[id];
    match node.data.kind() {
        NodeKind::Comment => return Child::Nothing,
        NodeKind::Text => return if node.is_whitespace_node() { Child::Space } else { Child::Stray },
        _ => {}
    }
    let Some(display) = node.display_in_place() else { return Child::Nothing };
    let is_out = node.primary_styles().is_some_and(|styles| styles.get_box().position.is_absolutely_positioned());
    match display.inside() {
        _ if is_out => Child::Home,
        DisplayInside::None => Child::Nothing,
        DisplayInside::Contents => Child::Home,
        _ if is_home(display) => Child::Home,
        _ => Child::Stray,
    }
}

/// The children of a box of a table with each run of strays in a box of its own, or nothing when all are at home.
pub(super) fn with_strays_boxed(
    doc: &mut BaseDocument,
    parent: NodeId,
    children: &[NodeId],
    is_home: IsAtHome,
    around: &PseudoElement,
    made: &mut ThinVec<NodeId>,
) -> Option<ThinVec<NodeId>> {
    if !children.iter().any(|child| matches!(child_of(doc, *child, is_home), Child::Stray)) {
        return None;
    }
    let mut all = ThinVec::new();
    let (mut run, mut spaces) = (ThinVec::new(), ThinVec::new());
    for child in children.iter().copied().map(Some).chain([None]) {
        match child.map(|id| (id, child_of(doc, id, is_home))) {
            Some((_, Child::Nothing)) => {}
            Some((id, Child::Space)) => spaces.push(id),
            Some((id, Child::Stray)) => {
                if run.is_empty() {
                    spaces.clear();
                }
                run.append(&mut spaces);
                run.push(id);
            }
            end => {
                spaces.clear();
                if !run.is_empty() {
                    let boxed = make_anonymous(doc, parent, around);
                    doc.nodes[boxed].children = std::mem::take(&mut run);
                    made.push(boxed);
                    all.push(boxed);
                }
                all.extend(end.map(|(id, _)| id));
            }
        }
    }
    Some(all)
}

/// The children of a box that is no table, with a table around each run of parts of one.
pub(super) fn with_tables(doc: &mut BaseDocument, parent: NodeId, made: &mut ThinVec<NodeId>) -> ThinVec<NodeId> {
    let children = doc.nodes[parent].children.clone();
    let mut all = ThinVec::new();
    let (mut run, mut spaces) = (ThinVec::new(), ThinVec::new());
    for child in children.into_iter().map(Some).chain([None]) {
        let node = child.map(|id| &doc.nodes[id]);
        if node.is_some_and(|node| node.display_in_place().is_some_and(is_part)) {
            if !run.is_empty() {
                run.append(&mut spaces);
            }
            run.extend(child);
            continue;
        }
        if !run.is_empty() {
            if node.is_some_and(|node| node.data.kind() == NodeKind::Comment || node.is_whitespace_node()) {
                spaces.extend(child);
                continue;
            }
            let table = make_anonymous(doc, parent, &PseudoElement::ServoAnonymousTable);
            doc.nodes[table].children = std::mem::take(&mut run);
            made.push(table);
            all.push(table);
            all.append(&mut spaces);
        }
        all.extend(child);
    }
    all
}
