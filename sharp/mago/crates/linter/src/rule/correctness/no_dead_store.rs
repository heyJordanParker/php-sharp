use indoc::indoc;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;

use crate::category::Category;
use crate::context::LintContext;
use crate::requirements::RuleRequirements;
use crate::rule::Config;
use crate::rule::LintRule;
use crate::rule::utils::variable_usage;
use crate::rule::utils::variable_usage::DeadStoreRecorder;
use crate::rule_meta::RuleMeta;
use crate::settings::RuleSettings;

#[derive(Debug, Clone)]
pub struct NoDeadStoreRule {
    meta: &'static RuleMeta,
    cfg: NoDeadStoreConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct NoDeadStoreConfig {
    pub level: Level,
}

impl Default for NoDeadStoreConfig {
    fn default() -> Self {
        Self { level: Level::Warning }
    }
}

impl Config for NoDeadStoreConfig {
    fn default_enabled() -> bool {
        false
    }

    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for NoDeadStoreRule {
    type Config = NoDeadStoreConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "No Dead Store",
            code: "no-dead-store",
            description: indoc! {"
                Flags assignments to a variable whose value is overwritten by a later
                assignment without being read in between. The earlier assignment is dead;
                its value never reaches anything observable.

                Detection is limited to linear (non-branching) flow. Writes inside conditional
                branches (if/else, loops, match arms, try paths, switch cases) don't pair up
                with writes in sibling branches, so this rule produces no false positives for
                code like `if ($cond) { $x = 1; } else { $x = 2; } return $x;`.

                Variables whose name starts with an underscore (`$_`, `$_foo`) are ignored.
                A `global` or `static` declaration counts as an overwrite, so a plain
                assignment whose value is discarded by a following `global`/`static` of the
                same name is reported; assignments to the bound variable afterwards are not.

                The rule analyses one function-like scope at a time. It bails out of any scope
                that uses variable variables (`$$x`, `${expr}`) or calls `extract()`.
            "},
            good_example: indoc! {r#"
                <?php

                function f() {
                    $x = compute();
                    return $x;
                }
            "#},
            bad_example: indoc! {r#"
                <?php

                function f() {
                    $x = 1; // dead - overwritten before being read
                    $x = compute();
                    return $x;
                }
            "#},
            category: Category::Correctness,
            requirements: RuleRequirements::None,
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::Function, NodeKind::Method, NodeKind::Closure];

        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        let Some(parts) = variable_usage::function_like_parts(node) else {
            return;
        };

        let usage: DeadStoreRecorder<'_> =
            variable_usage::analyze(parts.parameter_list, parts.body, parts.use_clause, parts.binds_this);
        if usage.bailed {
            return;
        }

        for (name, info) in &usage.info {
            if variable_usage::is_silenced_name(name) {
                continue;
            }

            for span in &info.dead_stores {
                let name_display = mago_bytes::BytesDisplay(name);
                ctx.collector.report(
                    Issue::new(
                        self.cfg.level(),
                        format!("Variable `{name_display}` is overwritten before its value is read."),
                    )
                    .with_code(self.meta.code)
                    .with_annotation(
                        Annotation::primary(*span).with_message(format!(
                            "`{name_display}` is assigned here but overwritten without being read"
                        )),
                    )
                    .with_help("Remove this assignment, or use the value before the next assignment."),
                );
            }
        }
    }
}
