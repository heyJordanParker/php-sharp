use indoc::indoc;
use schemars::JsonSchema;

use mago_php_version::PHPVersion;
use mago_php_version::PHPVersionRange;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;
use mago_text_edit::TextEdit;

use crate::category::Category;
use crate::context::LintContext;
use crate::requirements::RuleRequirements;
use crate::rule::Config;
use crate::rule::LintRule;
use crate::rule::utils::security::is_password;
use crate::rule_meta::RuleMeta;
use crate::settings::RuleSettings;

#[derive(Debug, Clone)]
pub struct SensitiveParameterRule {
    meta: &'static RuleMeta,
    cfg: SensitiveParameterConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct SensitiveParameterConfig {
    pub level: Level,
}

impl Default for SensitiveParameterConfig {
    fn default() -> Self {
        Self { level: Level::Error }
    }
}

impl Config for SensitiveParameterConfig {
    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for SensitiveParameterRule {
    type Config = SensitiveParameterConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "Sensitive Parameter",
            code: "sensitive-parameter",
            description: indoc! {r"
                Requires that parameters that are likely to contain sensitive information (e.g., passwords)
                are marked with the `#[SensitiveParameter]` attribute to prevent accidental logging or exposure.

                This rule only applies to PHP 8.2 and later, as the `SensitiveParameter` attribute was introduced in PHP 8.2.
            "},
            good_example: indoc! {r"
                <?php

                function login(string $username, #[SensitiveParameter] string $password): void {
                   // ...
                }
            "},
            bad_example: indoc! {r"
                <?php

                function login(string $username, string $password): void {
                   // ...
                }
            "},
            category: Category::Security,
            requirements: RuleRequirements::PHPVersion(PHPVersionRange::from(PHPVersion::PHP82)),
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::FunctionLikeParameter];

        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        let Node::FunctionLikeParameter(parameter) = node else {
            return;
        };

        if !is_password(parameter.variable.name) {
            return; // Not a password-related parameter, no issue
        }

        if parameter.hint.as_ref().is_some_and(is_boolean_like_hint) {
            return;
        }

        for attribute_list in &parameter.attribute_lists {
            for attribute in &attribute_list.attributes {
                let name = ctx.resolved_names.get(&attribute.name);

                if name.eq_ignore_ascii_case(b"SensitiveParameter") {
                    return; // Attribute found, no issue
                }
            }
        }

        let issue = Issue::new(self.cfg.level(), "Parameters that may contain sensitive information should be marked with the `#[SensitiveParameter]` attribute.")
            .with_code(self.meta.code)
            .with_annotation(Annotation::primary(parameter.variable.span).with_message("Sensitive parameter found here."))
            .with_note("Marking sensitive parameters helps prevent accidental logging or exposure of sensitive data in exception backtraces.")
            .with_help("Add the `#[SensitiveParameter]` attribute to the parameter declaration.");

        ctx.collector.propose(issue, |edits| {
            let start_position = parameter.start_position();

            edits.push(TextEdit::insert(start_position.offset, "#[\\SensitiveParameter] "));
        });
    }
}

fn is_boolean_like_hint(hint: &Hint<'_>) -> bool {
    match hint {
        Hint::Bool(_) | Hint::True(_) | Hint::False(_) | Hint::Null(_) => true,
        Hint::Nullable(nullable) => is_boolean_like_hint(nullable.hint),
        Hint::Parenthesized(parenthesized) => is_boolean_like_hint(parenthesized.hint),
        Hint::Union(union) => is_boolean_like_hint(union.left) && is_boolean_like_hint(union.right),
        _ => false,
    }
}
