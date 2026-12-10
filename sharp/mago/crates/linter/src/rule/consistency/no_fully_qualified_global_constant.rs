use indoc::indoc;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;
use mago_text_edit::Safety;
use mago_text_edit::TextEdit;

use crate::category::Category;
use crate::context::LintContext;
use crate::requirements::RuleRequirements;
use crate::rule::Config;
use crate::rule::LintRule;
use crate::rule_meta::RuleMeta;
use crate::settings::RuleSettings;

#[derive(Debug, Clone)]
pub struct NoFullyQualifiedGlobalConstantRule {
    meta: &'static RuleMeta,
    cfg: NoFullyQualifiedGlobalConstantConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct NoFullyQualifiedGlobalConstantConfig {
    pub level: Level,
}

impl Default for NoFullyQualifiedGlobalConstantConfig {
    fn default() -> Self {
        Self { level: Level::Help }
    }
}

impl Config for NoFullyQualifiedGlobalConstantConfig {
    fn default_enabled() -> bool {
        false
    }

    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for NoFullyQualifiedGlobalConstantRule {
    type Config = NoFullyQualifiedGlobalConstantConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "No Fully Qualified Global Constant",
            code: "no-fully-qualified-global-constant",
            description: indoc! {"
                Disallows fully-qualified references to global constants that could be shortened or imported.

                Instead of using the backslash prefix (e.g., `\\PHP_VERSION`),
                prefer an explicit `use const` import statement. This improves
                readability and keeps imports centralized at the top of the file.
            "},
            good_example: indoc! {r#"
                <?php

                namespace App;

                use const PHP_VERSION;

                $version = PHP_VERSION;
            "#},
            bad_example: indoc! {r#"
                <?php

                namespace App;

                $version = \PHP_VERSION;
            "#},
            category: Category::Consistency,
            requirements: RuleRequirements::None,
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::ConstantAccess];

        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        let Node::ConstantAccess(access) = node else {
            return;
        };

        let identifier = access.name;

        if !identifier.is_fully_qualified() {
            return;
        }

        let constant_name_bytes = mago_bytes::trim_start_byte(identifier.value(), b'\\');

        // Skip true, false, null — these are language keywords.
        let name_lower = constant_name_bytes.to_ascii_lowercase();
        if matches!(name_lower.as_slice(), b"true" | b"false" | b"null") {
            return;
        }

        let short_name_bytes = constant_name_bytes.rsplit(|&b| b == b'\\').next().unwrap_or(constant_name_bytes);
        let fqn_span = identifier.span();

        let resolution = ctx.import_constant(constant_name_bytes);

        let constant_name = mago_bytes::BytesDisplay(constant_name_bytes);
        let short_name = mago_bytes::BytesDisplay(short_name_bytes);

        let (title, help) = match &resolution {
            Some(res) if res.is_already_available() && res.local_name.as_bytes() != short_name_bytes => (
                "Fully-qualified constant access can be replaced with an existing alias.",
                format!(
                    "`{constant_name}` is already imported as `{}`; replace the reference with it.",
                    res.local_name
                ),
            ),
            Some(res) if res.is_already_available() => (
                "Fully-qualified constant access is already in scope.",
                format!("`{constant_name}` is already reachable as `{}`; drop the leading `\\`.", res.local_name),
            ),
            Some(_) | None => (
                "Fully-qualified constant access detected.",
                format!("Add `use const {constant_name};` and reference `{short_name}` directly."),
            ),
        };

        let issue = Issue::new(self.cfg.level, title)
            .with_code(self.meta.code)
            .with_annotation(
                Annotation::primary(fqn_span)
                    .with_message(format!("The constant `\\{constant_name}` uses a fully-qualified name")),
            )
            .with_note("Fully-qualified constant access bypasses the import system, making it harder to see which global constants a file depends on.")
            .with_help(help);

        match resolution {
            Some(resolution) => {
                ctx.collector.propose(issue, |edits| {
                    edits.push(TextEdit::replace(fqn_span, resolution.local_name.as_bytes()));
                    if let Some(use_edit) = resolution.use_statement_edit {
                        edits.push(use_edit.with_safety(Safety::Safe));
                    }
                });
            }
            None => {
                ctx.collector.report(issue);
            }
        }
    }
}
