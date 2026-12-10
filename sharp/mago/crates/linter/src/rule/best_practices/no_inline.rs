use indoc::indoc;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;

use crate::category::Category;
use crate::context::LintContext;
use crate::requirements::RuleRequirements;
use crate::rule::Config;
use crate::rule::LintRule;
use crate::rule_meta::RuleMeta;
use crate::settings::RuleSettings;

#[derive(Debug, Clone)]
pub struct NoInlineRule {
    meta: &'static RuleMeta,
    cfg: NoInlineConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct NoInlineConfig {
    pub level: Level,
}

impl Default for NoInlineConfig {
    fn default() -> Self {
        Self { level: Level::Error }
    }
}

impl Config for NoInlineConfig {
    fn level(&self) -> Level {
        self.level
    }

    fn default_enabled() -> bool {
        false
    }
}

impl LintRule for NoInlineRule {
    type Config = NoInlineConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "No Inline",
            code: "no-inline",
            description: indoc! {"
                Disallows inline content (text outside of PHP tags) in source files.

                Most modern PHP applications are source-code only and do not use PHP as a templating
                language. Inline content before `<?php`, after `?>`, or between PHP tags is typically
                unintentional and can cause issues such as unexpected output or \"headers already sent\"
                errors.

                This rule is disabled by default and is intended for codebases that do not use PHP
                templates.
            "},
            good_example: indoc! {r#"
                <?php

                namespace App;

                echo "Hello, world!";
            "#},
            bad_example: indoc! {r#"
                Hello
                <?php

                echo "Hello, world!";

                ?>
                Goodbye
            "#},
            category: Category::BestPractices,
            requirements: RuleRequirements::None,
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::Inline];

        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        let Node::Inline(inline) = node else {
            return;
        };

        let issue = Issue::new(self.cfg.level(), "Inline content is not allowed outside of PHP tags.")
            .with_code(self.meta.code)
            .with_annotation(Annotation::primary(inline.span()).with_message("This inline content should be removed"))
            .with_note("Modern PHP applications should not contain content outside of PHP tags.")
            .with_help("Remove the inline content, or move it inside PHP tags using `echo`.");

        ctx.collector.report(issue);
    }
}
