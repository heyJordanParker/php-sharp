use indoc::indoc;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_syntax::cst::Expression;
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
pub struct DisallowedTypeInstantiationRule {
    meta: &'static RuleMeta,
    cfg: DisallowedTypeInstantiationConfig,
}

/// An entry that can be either a simple string or an object with name and optional help and level override.
#[derive(Debug, Clone, Eq, PartialEq, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(untagged))]
pub enum DisallowedTypeEntry {
    /// Simple string entry (just the name).
    Simple(String),
    /// Entry with name and optional help message and level override.
    Advanced {
        name: String,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        help: Option<String>,
        /// Optional level that supersedes the top-level config level for this entry.
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        level: Option<Level>,
    },
}

impl DisallowedTypeEntry {
    /// Returns the name of the disallowed type.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            DisallowedTypeEntry::Simple(name) => name,
            DisallowedTypeEntry::Advanced { name, .. } => name,
        }
    }

    /// Returns the custom help message, if any.
    #[must_use]
    pub fn help(&self) -> Option<&str> {
        match self {
            DisallowedTypeEntry::Simple(_) => None,
            DisallowedTypeEntry::Advanced { help, .. } => help.as_deref(),
        }
    }

    /// Returns the entry-specific level, if any, which supersedes the top-level config level.
    #[must_use]
    pub fn level(&self) -> Option<Level> {
        match self {
            DisallowedTypeEntry::Simple(_) => None,
            DisallowedTypeEntry::Advanced { level, .. } => *level,
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct DisallowedTypeInstantiationConfig {
    pub level: Level,
    #[cfg_attr(feature = "serde", serde(default))]
    pub types: Vec<DisallowedTypeEntry>,
}

impl Default for DisallowedTypeInstantiationConfig {
    fn default() -> Self {
        Self { level: Level::Warning, types: Vec::new() }
    }
}

impl Config for DisallowedTypeInstantiationConfig {
    fn level(&self) -> Level {
        self.level
    }

    fn default_enabled() -> bool {
        false
    }
}

impl LintRule for DisallowedTypeInstantiationRule {
    type Config = DisallowedTypeInstantiationConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "Disallowed Type Instantiation",
            code: "disallowed-type-instantiation",
            description: indoc! {r"
                Flags direct instantiation of specific types that are disallowed via rule configuration.

                This rule helps enforce architectural patterns such as factory methods or provider patterns
                by preventing direct instantiation of specific classes. This is useful for ensuring consistent
                configuration, centralizing object creation, and maintaining architectural boundaries.

                Each entry can be a simple string or an object with `name`, an optional `help`,
                and an optional `level` that supersedes the top-level `level` for that entry:

                ```toml
                [linter.rules]
                disallowed-type-instantiation = {
                    enabled = true,
                    types = [
                        'HttpService\\Client',
                        { name = 'DatabaseConnection', help = 'Use DatabaseFactory::create() instead' },
                        { name = 'LegacyService', level = 'error' },
                        { name = 'LegacyService', help = 'Use ShinyNewService instead', level = 'error' },
                    ]
                }
                ```
            "},
            good_example: indoc! {r"
                <?php

                // Using factory pattern instead of direct instantiation
                $client = ClientProvider::getClient();
            "},
            bad_example: indoc! {r"
                <?php

                // Direct instantiation of disallowed type
                $client = new HttpService\Client();

                // Another disallowed instantiation
                $db = new DatabaseConnection('localhost', 'user', 'pass');
            "},
            category: Category::Security,
            requirements: RuleRequirements::None,
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::Instantiation];
        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config.clone() }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        let Node::Instantiation(instantiation) = node else {
            return;
        };

        let Expression::Identifier(identifier) = instantiation.class else {
            return;
        };

        let class_name = ctx.lookup_name(identifier);

        for entry in &self.cfg.types {
            let disallowed_type = entry.name();
            if !class_name.eq_ignore_ascii_case(disallowed_type.as_bytes()) {
                continue;
            }

            let help_text = entry.help().unwrap_or(
                "Use an alternative factory or provider pattern, or update your configuration if this restriction is no longer needed.",
            );

            let level = entry.level().unwrap_or(self.cfg.level);

            let issue = Issue::new(
                level,
                format!("Direct instantiation of type `{disallowed_type}` is disallowed."),
            )
            .with_code(self.meta.code)
            .with_annotation(
                Annotation::primary(instantiation.span())
                    .with_message(format!("direct instantiation of disallowed type `{disallowed_type}`")),
            )
            .with_note(format!(
                "The type `{disallowed_type}` is explicitly disallowed from being instantiated directly by your project configuration."
            ))
            .with_help(help_text);

            ctx.collector.report(issue);

            return;
        }
    }
}
