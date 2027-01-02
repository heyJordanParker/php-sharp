//! The top layer: open modal dialogs and popovers, which stand over the page as if the root element held them,
//! so no box around them moves, clips or covers them.

use blitz_traits::node_id::NodeId;
use style::{
    dom::TElement, properties::ComputedValues, selector_parser::{PseudoElement, RestyleDamage}, servo_arc::Arc, shared_lock::StylesheetGuards,
    stylist::RuleInclusion,
};

use super::{construct::create_pseudo_box, damage::ALL_DAMAGE};
use crate::{BaseDocument, node::NodeFlags, stylo::BlitzNode};

impl BaseDocument {
    /// Puts an element over everything that is in the top layer, or takes it out of it.
    pub fn set_on_top(&mut self, id: NodeId, on: bool) {
        if !on && !self.nodes[id].flags.is_on_top() {
            return;
        }
        if let Some(at) = self.held.tops.iter().position(|one| one.0 == id) {
            if let Some(backdrop) = self.held.tops.remove(at).1 {
                self.remove_and_drop_pe(backdrop);
            }
        }
        if on {
            self.held.tops.push((id, None));
        }
        self.nodes[id].flags.set(NodeFlags::IS_ON_TOP, on);
        self.nodes[id].insert_damage(ALL_DAMAGE);
        let root = self.try_root_element().map(|root| root.id);
        for one in [self.nodes[id].parent, root].into_iter().flatten() {
            self.nodes[one].insert_damage(ALL_DAMAGE);
        }
    }

    /// The elements of the top layer, the lowest first.
    pub fn top_layer(&self) -> Vec<NodeId> {
        self.held.tops.iter().map(|one| one.0).collect()
    }

    /// The box behind an element of the top layer.
    pub fn backdrop(&self, id: NodeId) -> Option<NodeId> {
        if !self.nodes[id].flags.is_on_top() {
            return None;
        }
        self.held.tops.iter().find(|one| one.0 == id)?.1
    }

    /// The boxes of the top layer, in the order they are painted.
    pub(crate) fn top_layer_boxes(&self) -> Vec<NodeId> {
        let has_box = |id: &NodeId| self.nodes[*id].is_out_of_flow();
        self.held.tops.iter().filter(|one| self.nodes[one.0].primary_styles().is_some()).flat_map(|one| [one.1, Some(one.0)]).flatten().filter(has_box).collect()
    }

    /// Gives each element of the top layer the box behind it that its style asks for.
    pub(crate) fn resolve_top_layer(&mut self) {
        for at in 0..self.held.tops.len() {
            let (id, backdrop) = self.held.tops[at];
            let style = self.backdrop_style(id).filter(|style| !style.get_box().display.is_none());
            let made = match (backdrop, style) {
                (None, None) => continue,
                (None, Some(style)) => {
                    let made = create_pseudo_box(self, id, &style);
                    self.nodes[made].flags.insert(NodeFlags::IS_ON_TOP);
                    Some(made)
                }
                (Some(old), None) => {
                    self.remove_and_drop_pe(old);
                    None
                }
                (Some(old), Some(style)) => {
                    self.restyle_backdrop(old, style);
                    continue;
                }
            };
            self.held.tops[at].1 = made;
            if let Some(root) = self.try_root_element().map(|root| root.id) {
                self.nodes[root].insert_damage(ALL_DAMAGE);
            }
        }
    }

    fn restyle_backdrop(&mut self, id: NodeId, style: Arc<ComputedValues>) {
        let node = &mut self.nodes[id];
        node.record_out_of_flow(&style);
        let damage = {
            let Some(mut data) = node.try_stylo_element_data_mut().and_then(|data| data.get_mut()) else { return };
            let Some(old) = data.styles.primary.as_ref() else { return };
            let damage = RestyleDamage::compute_style_difference::<BlitzNode>(old, &style).damage;
            data.styles.primary = Some(style);
            damage
        };
        if !damage.is_empty() {
            node.insert_damage(damage);
            self.pending_style_image_nodes.push(id);
        }
    }

    fn backdrop_style(&self, id: NodeId) -> Option<Arc<ComputedValues>> {
        let element = BlitzNode(&self.nodes[id]);
        let style = self.nodes[id].primary_styles().filter(|style| !style.get_box().display.is_none())?;
        let guard = self.guard.read();
        debug_assert!(element.has_data());
        self.stylist.lazily_compute_pseudo_element_style(
            &StylesheetGuards::same(&guard), element, &PseudoElement::Backdrop, RuleInclusion::All, &style, false, None,
        )
    }
}
