use indoc::indoc;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;
use mago_syntax::cst::PropertyItem;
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
pub struct NoNullPropertyInitRule {
    meta: &'static RuleMeta,
    cfg: NoNullPropertyInitConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct NoNullPropertyInitConfig {
    pub level: Level,
}

impl Default for NoNullPropertyInitConfig {
    fn default() -> Self {
        Self { level: Level::Help }
    }
}

impl Config for NoNullPropertyInitConfig {
    fn default_enabled() -> bool {
        false
    }

    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for NoNullPropertyInitRule {
    type Config = NoNullPropertyInitConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "No Null Property Initialization",
            code: "no-null-property-init",
            description: indoc! {"
                Detects redundant `= null` initialization on untyped properties.

                Untyped properties already default to `null`, making an explicit
                `= null` initializer unnecessary.
            "},
            good_example: indoc! {r"
                <?php

                class Foo {
                    public $name;
                }
            "},
            bad_example: indoc! {r"
                <?php

                class Foo {
                    public $name = null;
                }
            "},
            category: Category::Redundancy,
            requirements: RuleRequirements::None,
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::PlainProperty];

        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        let Node::PlainProperty(property) = node else {
            return;
        };

        // Typed properties become uninitialized without an explicit initializer,
        // so this rule only applies to untyped properties.
        if property.hint.is_some() {
            return;
        }

        for item in property.items.iter() {
            let PropertyItem::Concrete(concrete) = item else {
                continue;
            };

            // Check if the value is `null`
            let is_null = matches!(concrete.value, Expression::Literal(Literal::Null(_)));
            if !is_null {
                continue;
            }

            let issue = Issue::new(self.cfg.level(), "Redundant `= null` initialization on untyped property")
                .with_code(self.meta.code)
                .with_annotation(Annotation::primary(concrete.value.span()).with_message("This `= null` is redundant"))
                .with_note("Untyped properties default to `null` without explicit initialization.")
                .with_help("Remove the `= null` assignment");

            ctx.collector.propose(issue, |edits| {
                // Remove from the equals sign through the null value
                edits.push(TextEdit::delete(TextRange::new(
                    concrete.equals.start_offset(),
                    concrete.value.span().end_offset(),
                )));
            });
        }
    }
}
