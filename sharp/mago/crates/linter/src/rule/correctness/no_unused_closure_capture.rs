use indoc::indoc;
use mago_hash::HashSet;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_syntax::cst::Closure;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;

use crate::category::Category;
use crate::context::LintContext;
use crate::requirements::RuleRequirements;
use crate::rule::Config;
use crate::rule::LintRule;
use crate::rule::utils::variable_usage;
use crate::rule_meta::RuleMeta;
use crate::settings::RuleSettings;

#[derive(Debug, Clone)]
pub struct NoUnusedClosureCaptureRule {
    meta: &'static RuleMeta,
    cfg: NoUnusedClosureCaptureConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct NoUnusedClosureCaptureConfig {
    pub level: Level,
}

impl Default for NoUnusedClosureCaptureConfig {
    fn default() -> Self {
        Self { level: Level::Warning }
    }
}

impl Config for NoUnusedClosureCaptureConfig {
    fn default_enabled() -> bool {
        false
    }

    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for NoUnusedClosureCaptureRule {
    type Config = NoUnusedClosureCaptureConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "No Unused Closure Capture",
            code: "no-unused-closure-capture",
            description: indoc! {"
                Flags variables in a closure's `use (...)` clause that are never read
                or written inside the closure body.

                Captures only earn their keep when the body refers to them. A capture
                that nothing observes is usually a leftover from a refactor or a typo
                in the captured name.

                Names beginning with an underscore (`$_`, `$_foo`) are treated as
                intentionally-discarded and are ignored. By-reference captures
                (`use (&$x)`) are also ignored — they are commonly used for their
                side-effect on the outer scope, even when the inner body doesn't
                otherwise touch the binding. The rule bails out of any closure body
                that uses variable variables (`$$x`, `${expr}`) or calls `extract()`.
            "},
            good_example: indoc! {r#"
                <?php

                $base = 10;
                $add = function (int $x) use ($base): int {
                    return $x + $base;
                };
            "#},
            bad_example: indoc! {r#"
                <?php

                $base = 10;
                $add = function (int $x) use ($base): int {
                    return $x;
                };
            "#},
            category: Category::Correctness,
            requirements: RuleRequirements::None,
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::Closure];

        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        let Node::Closure(Closure { use_clause: Some(use_clause), body, .. }) = node else {
            return;
        };

        let captures: Vec<_> = use_clause
            .variables
            .iter()
            .filter(|cap| cap.ampersand.is_none())
            .filter(|cap| !variable_usage::is_silenced_name(cap.variable.name))
            .collect();
        if captures.is_empty() {
            return;
        }

        let interest: HashSet<&'arena [u8]> = captures.iter().map(|cap| cap.variable.name).collect();
        let usage = variable_usage::collect_used_names(body, interest);
        if usage.bailed {
            return;
        }

        for cap in captures {
            let name = cap.variable.name;
            if usage.referenced.contains(name) {
                continue;
            }

            let name_display = mago_bytes::BytesDisplay(name);
            ctx.collector.report(
                Issue::new(self.cfg.level(), format!("Closure capture `{name_display}` is unused."))
                    .with_code(self.meta.code)
                    .with_annotation(
                        Annotation::primary(cap.variable.span).with_message(format!(
                            "`{name_display}` is captured here but never read in the closure body"
                        )),
                    )
                    .with_note("If you only need to mutate the outer binding, use `&` to capture by reference.")
                    .with_help("Remove this capture, or reference it inside the closure body."),
            );
        }
    }
}
