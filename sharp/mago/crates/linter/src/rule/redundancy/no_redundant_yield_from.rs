use indoc::indoc;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;
use mago_text_edit::TextEdit;
use mago_text_edit::TextRange;

use crate::category::Category;
use crate::context::LintContext;
use crate::requirements::RuleRequirements;
use crate::rule::Config;
use crate::rule::LintRule;
use crate::rule_meta::RuleMeta;
use crate::settings::RuleSettings;

#[derive(Debug, Clone)]
pub struct NoRedundantYieldFromRule {
    meta: &'static RuleMeta,
    cfg: NoRedundantYieldFromConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct NoRedundantYieldFromConfig {
    pub level: Level,
}

impl Default for NoRedundantYieldFromConfig {
    fn default() -> Self {
        Self { level: Level::Help }
    }
}

impl Config for NoRedundantYieldFromConfig {
    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for NoRedundantYieldFromRule {
    type Config = NoRedundantYieldFromConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "No Redundant Yield From",
            code: "no-redundant-yield-from",
            description: indoc! {"
                Detects redundant use of `yield from` with single-element array literals.

                Using `yield from` with a single-element array literal creates unnecessary
                overhead in the generated opcodes. Direct `yield` is simpler and more efficient.
            "},
            good_example: indoc! {r"
                <?php

                function gen(): Generator {
                    yield 1;
                    yield 'foo' => new stdClass();
                }
            "},
            bad_example: indoc! {r"
                <?php

                function gen(): Generator {
                    yield from [1];
                    yield from ['foo' => new stdClass()];
                }
            "},
            category: Category::Redundancy,
            requirements: RuleRequirements::None,
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::YieldFrom];
        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        let Node::YieldFrom(yield_from) = node else {
            return;
        };

        let elements = match yield_from.iterator {
            Expression::Array(array) => &array.elements,
            Expression::LegacyArray(legacy_array) => &legacy_array.elements,
            _ => return,
        };

        if elements.nodes.len() != 1 {
            return;
        }

        let element = &elements.nodes[0];

        if element.is_variadic() || element.is_missing() {
            return;
        }

        // Build the issue
        let issue = Issue::new(
            self.cfg.level(),
            "Redundant `yield from` with single-element array: use direct `yield` instead.",
        )
        .with_code(self.meta.code)
        .with_annotation(
            Annotation::primary(yield_from.from.span())
                .with_message("Unnecessary `from` keyword with single-element array"),
        )
        .with_annotation(
            Annotation::secondary(yield_from.iterator.span())
                .with_message("Single-element array creates unnecessary overhead"),
        )
        .with_note("Direct `yield` avoids the array allocation and iteration.")
        .with_note("This is more efficient and easier to read.")
        .with_help("Replace with direct `yield` for better performance.");

        ctx.collector.propose(issue, |edits| {
            let yield_end = yield_from.r#yield.span.end.offset;
            let element_start = element.span().start.offset;
            let element_end = element.span().end.offset;

            edits.push(TextEdit::replace(TextRange::new(yield_end, element_start), " "));

            let close_end = match yield_from.iterator {
                Expression::Array(array) => array.right_bracket.end.offset,
                Expression::LegacyArray(legacy_array) => legacy_array.right_parenthesis.end.offset,
                #[allow(clippy::unreachable)]
                _ => unreachable!("Already filtered out non-array literals"),
            };

            edits.push(TextEdit::delete(TextRange::new(element_end, close_end)));
        });
    }
}
