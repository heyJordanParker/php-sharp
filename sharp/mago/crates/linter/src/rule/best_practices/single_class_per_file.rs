use indoc::indoc;
use mago_hash::HashSet;
use mago_hash::HashSetExt;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Descend;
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
pub struct SingleClassPerFileRule {
    meta: &'static RuleMeta,
    cfg: SingleClassPerFileConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct SingleClassPerFileConfig {
    pub level: Level,
}

impl Default for SingleClassPerFileConfig {
    fn default() -> Self {
        Self { level: Level::Warning }
    }
}

impl Config for SingleClassPerFileConfig {
    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for SingleClassPerFileRule {
    type Config = SingleClassPerFileConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "Single Class Per File",
            code: "single-class-per-file",
            description: indoc! {"
                Ensures that each file contains at most one class-like definition (class, interface, enum, or trait).
            "},
            good_example: indoc! {r#"
                <?php

                namespace App;

                class Foo
                {
                }
            "#},
            bad_example: indoc! {r#"
                <?php

                namespace App;

                class Foo
                {
                }

                class Bar
                {
                }
            "#},
            category: Category::BestPractices,
            requirements: RuleRequirements::None,
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::Program];

        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        let Node::Program(program) = node else {
            return;
        };

        let mut definitions: Vec<(&'static str, &[u8], Span)> = Vec::new();
        Node::Program(program).for_each_descendant(|node| {
            match node {
                Node::Class(class) => definitions.push(("class", class.name.value, class.name.span())),
                Node::Interface(interface) => {
                    definitions.push(("interface", interface.name.value, interface.name.span()));
                }
                Node::Trait(r#trait) => definitions.push(("trait", r#trait.name.value, r#trait.name.span())),
                Node::Enum(r#enum) => definitions.push(("enum", r#enum.name.value, r#enum.name.span())),
                _ => {}
            }

            Descend::Yes
        });

        let mut seen = HashSet::with_capacity(2);
        definitions.retain(|d| seen.insert(d.1));

        if definitions.len() <= 1 {
            return;
        }

        let (first_kind, first_name, first_span) = definitions[0];
        let first_name_display = mago_bytes::BytesDisplay(first_name);

        for &(kind, name, span) in &definitions[1..] {
            let name_display = mago_bytes::BytesDisplay(name);
            let issue = Issue::new(
                self.cfg.level(),
                format!("File contains multiple class-like definitions; found {kind} `{name_display}` but {first_kind} `{first_name_display}` is already defined in this file."),
            )
            .with_code(self.meta.code)
            .with_annotation(Annotation::primary(span).with_message(format!("{kind} `{name_display}` defined here")))
            .with_annotation(
                Annotation::secondary(first_span)
                    .with_message(format!("First {first_kind} `{first_name_display}` defined here")),
            )
            .with_help("Move each class-like definition into its own file.");

            ctx.collector.report(issue);
        }
    }
}
