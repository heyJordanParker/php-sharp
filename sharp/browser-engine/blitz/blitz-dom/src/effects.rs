//! The animations that scripts run, and those of the styles as scripts see them.

use std::sync::atomic::Ordering;

use blitz_traits::node_id::NodeId;
use style::animation::{AnimationSetKey, AnimationState, KeyframesIterationState, ScriptedAnimation};
use style::dom::OpaqueNode;
use style::invalidation::element::restyle_hints::RestyleHint;
use style::properties::longhands::animation_composition::computed_value::single_value::T as Composition;
use style::properties::longhands::animation_fill_mode::computed_value::single_value::T as Fill;
use style::selector_parser::PseudoElement;
use style::stylesheets::keyframes_rule::KeyframesAnimation;
use style::properties::longhands::animation_direction::computed_value::single_value::T as Direction;
use style::parser::Parse;
use style::stylesheets::{CssRule, CssRuleType, Origin};
use style::values::specified::easing as specified;
use style::values::generics::easing::BeforeFlag;

use crate::BaseDocument;

/// What a script's animation does to an element. `keyframes` is what a `@keyframes` rule holds.
pub struct Effect<'a> {
    pub node: NodeId,
    pub pseudo: Option<&'a str>,
    pub id: u64,
    pub keyframes: &'a str,
    pub composite: &'a str,
}

/// An animation or a transition of the styles, with its times in seconds of the document's time.
pub struct StyleAnimation {
    pub node: NodeId,
    pub pseudo: Option<&'static str>,
    /// The property of a transition, or the name of an animation.
    pub name: String,
    pub is_transition: bool,
    pub starts: f64,
    pub delay: f64,
    pub duration: f64,
    pub iterations: f64,
    pub fill: &'static str,
    pub direction: &'static str,
    pub is_paused: bool,
    /// Where a transition comes from, where it goes to, and its easing.
    pub between: Option<[String; 3]>,
}

fn key(node: NodeId, pseudo: Option<&str>) -> AnimationSetKey {
    let pseudo = pseudo.and_then(|name| match name.trim_start_matches(':') {
        "before" => Some(PseudoElement::Before),
        "after" => Some(PseudoElement::After),
        _ => None,
    });
    AnimationSetKey::new(OpaqueNode(node.as_u64() as usize), pseudo)
}

impl BaseDocument {
    /// Moves a script's animation to a part of its way, or takes its effect away when that is `None`.
    pub fn move_effect(&mut self, effect: &Effect, progress: Option<f64>) {
        let Effect { node, pseudo, id, keyframes, composite } = *effect;
        let key = key(node, pseudo);
        {
            let mut sets = self.animations.sets.write();
            let known = sets.get_mut(&key).and_then(|set| set.scripted.iter_mut().find(|one| one.id == id));
            match (known, progress) {
                (Some(known), _) => known.move_to(progress),
                (None, None) => return,
                (None, Some(_)) => {
                    let composite = match composite {
                        "add" => Composition::Add,
                        "accumulate" => Composition::Accumulate,
                        _ => Composition::Replace,
                    };
                    let Some(keyframes) = self.read_keyframes(keyframes) else { return };
                    let mut made = ScriptedAnimation::new(id, keyframes, composite);
                    made.move_to(progress);
                    let set = sets.entry(key).or_default();
                    let place = set.scripted.partition_point(|one| one.id < id);
                    set.scripted.insert(place, made);
                }
            }
        }
        let Some(node) = self.nodes.get_mut(node) else { return };
        if let Some(element) = node.element_data() {
            element.may_have_animations.store(true, Ordering::Relaxed);
        }
        node.set_restyle_hint(RestyleHint::RESTYLE_SELF);
    }

    fn read_keyframes(&self, text: &str) -> Option<KeyframesAnimation> {
        let sheet = self.make_stylesheet(format!("@keyframes effect {{ {text} }}"), Origin::Author);
        let guard = self.guard.read();
        let contents = sheet.0.contents.read_with(&guard);
        contents.rules(&guard).iter().find_map(|rule| match rule {
            CssRule::Keyframes(rule) => Some(KeyframesAnimation::from_keyframes(&rule.read_with(&guard).keyframes, None, &guard)),
            _ => None,
        })
    }

    /// How far an easing of CSS has brought something at a part of its time, when it is one.
    pub fn ease(&self, easing: &str, at: f64, is_before: bool) -> Option<f64> {
        let context = self.stylo_parser_context(CssRuleType::Style);
        let mut text = cssparser::Parser::new(easing);
        let function = text.parse_entirely(|text| specified::TimingFunction::parse(&context, text)).ok()?.to_computed_value_without_context();
        let before = if is_before { BeforeFlag::Set } else { BeforeFlag::Unset };
        Some(function.calculate_output(at, before, 1e-7))
    }

    /// The transitions and animations that the styles run now.
    pub fn style_animations(&self) -> Vec<StyleAnimation> {
        let sets = self.animations.sets.read();
        let under_way = |state: &AnimationState| !matches!(state, AnimationState::Canceled | AnimationState::Finished);
        let mut all = Vec::new();
        for (key, set) in sets.iter() {
            let node = NodeId::from_u64(key.node.0 as u64);
            let pseudo = key.pseudo_element.as_ref().map(|pseudo| if *pseudo == PseudoElement::Before { "::before" } else { "::after" });
            for one in set.transitions.iter().filter(|one| under_way(&one.state)) {
                let duration = one.property_animation.duration;
                let name = one.property_animation.property_id().name().into_owned();
                all.push(StyleAnimation { node, pseudo, name, is_transition: true, starts: one.start_time, delay: one.delay, duration, iterations: 1.0, fill: "backwards", direction: "normal", is_paused: false, between: Some(one.property_animation.texts()) });
            }
            for one in &set.animations {
                let fill = match one.fill_mode {
                    Fill::None => "none",
                    Fill::Forwards => "forwards",
                    Fill::Backwards => "backwards",
                    Fill::Both => "both",
                };
                if !under_way(&one.state) && (one.state == AnimationState::Canceled || matches!(one.fill_mode, Fill::None | Fill::Backwards)) {
                    continue;
                }
                let direction = match one.direction {
                    Direction::Normal => "normal",
                    Direction::Reverse => "reverse",
                    Direction::Alternate => "alternate",
                    Direction::AlternateReverse => "alternate-reverse",
                };
                let (done, iterations) = match one.iteration_state {
                    KeyframesIterationState::Infinite(done) => (done, f64::INFINITY),
                    KeyframesIterationState::Finite(done, all) => (done, all),
                };
                let starts = one.started_at - done * one.duration;
                let is_paused = matches!(one.state, AnimationState::Paused(_));
                all.push(StyleAnimation { node, pseudo, name: one.name.to_string(), is_transition: false, starts, delay: one.delay, duration: one.duration, iterations, fill, direction, is_paused, between: None });
            }
        }
        drop(sets);
        all.sort_by_cached_key(|one| {
            let name = if one.is_transition { one.name.clone() } else { String::new() };
            (self.tree_place(one.node), one.pseudo, !one.is_transition, (one.starts * 1e6) as i64, name)
        });
        all
    }

    /// Ends a transition or an animation of the styles at `now`, or takes it away.
    pub fn end_style_animation(&mut self, node: NodeId, pseudo: Option<&str>, name: &str, is_transition: bool, is_cancel: bool, now: f64) {
        let key = key(node, pseudo);
        {
            let mut sets = self.animations.sets.write();
            let Some(set) = sets.get_mut(&key) else { return };
            if is_transition {
                for one in set.transitions.iter_mut().filter(|one| one.property_animation.property_id().name() == name) {
                    // One that is over keeps the next style from starting it again.
                    if is_cancel { one.state = AnimationState::Finished } else { one.start_time = now - one.property_animation.duration }
                }
            } else {
                for one in set.animations.iter_mut().filter(|one| *one.name == *name) {
                    if is_cancel { one.state = AnimationState::Canceled } else { one.started_at = now - one.duration * one.current_iteration_end_progress().max(1.0) }
                }
            }
        }
        if let Some(node) = self.nodes.get_mut(node) {
            node.set_restyle_hint(RestyleHint::RESTYLE_SELF);
        }
    }
}
