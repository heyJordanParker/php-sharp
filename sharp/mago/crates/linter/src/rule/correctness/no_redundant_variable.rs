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
use crate::rule::utils::variable_usage::RedundantRecorder;
use crate::rule_meta::RuleMeta;
use crate::settings::RuleSettings;

#[derive(Debug, Clone)]
pub struct NoRedundantVariableRule {
    meta: &'static RuleMeta,
    cfg: NoRedundantVariableConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct NoRedundantVariableConfig {
    pub level: Level,
}

impl Default for NoRedundantVariableConfig {
    fn default() -> Self {
        Self { level: Level::Warning }
    }
}

impl Config for NoRedundantVariableConfig {
    fn default_enabled() -> bool {
        false
    }

    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for NoRedundantVariableRule {
    type Config = NoRedundantVariableConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "No Redundant Variable",
            code: "no-redundant-variable",
            description: indoc! {"
                Flags variables that are written or declared but whose value is never read.

                Detects fully-unused variables (assigned and never referenced) as well as
                variables whose only mention is on the write side — for example, an
                undefined name passed to a function as a potential by-reference output where
                the result is never observed by the caller.

                Variables whose name starts with an underscore (`$_`, `$_foo`) are treated as
                intentionally-discarded and are ignored. Variables declared via `global` or
                `static` are also ignored, since they are bindings to external scope.

                The rule analyses one function-like scope at a time. It bails out of any scope
                that uses variable variables (`$$x`, `${expr}`) or calls `extract()`, since
                those introduce names the linter cannot resolve.
            "},
            good_example: indoc! {r#"
                <?php

                function greet(string $name): string
                {
                    $greeting = "Hello, $name!";

                    return $greeting;
                }
            "#},
            bad_example: indoc! {r#"
                <?php

                function greet(string $name): string
                {
                    $unused = compute_something();

                    return "Hello, $name!";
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

        let usage: RedundantRecorder<'_> =
            variable_usage::analyze(parts.parameter_list, parts.body, parts.use_clause, parts.binds_this);
        if usage.bailed {
            return;
        }

        for (name, info) in &usage.info {
            if info.do_not_flag {
                continue;
            }

            if variable_usage::is_silenced_name(name) {
                continue;
            }

            let Some(span) = info.pending_write else {
                continue;
            };

            let bare = name.strip_prefix(b"$").unwrap_or(name);
            let name_display = mago_bytes::BytesDisplay(name);
            let bare_display = mago_bytes::BytesDisplay(bare);
            ctx.collector.report(
                Issue::new(self.cfg.level(), format!("Variable `{name_display}` is assigned but never used."))
                    .with_code(self.meta.code)
                    .with_annotation(
                        Annotation::primary(span)
                            .with_message(format!("`{name_display}` is written here but its value is never observed")),
                    )
                    .with_note(
                        "If this is intentional (e.g. a discarded by-reference output), rename to `$_` or `$_<name>`.",
                    )
                    .with_help(format!(
                        "Remove the assignment, or rename the variable to `$_{bare_display}` to silence this rule."
                    )),
            );
        }
    }
}
