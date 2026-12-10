use indoc::indoc;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Identifier;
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
pub struct NoFullyQualifiedGlobalClassLikeRule {
    meta: &'static RuleMeta,
    cfg: NoFullyQualifiedGlobalClassLikeConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct NoFullyQualifiedGlobalClassLikeConfig {
    pub level: Level,
}

impl Default for NoFullyQualifiedGlobalClassLikeConfig {
    fn default() -> Self {
        Self { level: Level::Help }
    }
}

impl Config for NoFullyQualifiedGlobalClassLikeConfig {
    fn default_enabled() -> bool {
        false
    }

    fn level(&self) -> Level {
        self.level
    }
}

impl NoFullyQualifiedGlobalClassLikeRule {
    fn report_if_fq<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, identifier: Identifier<'arena>) {
        if !identifier.is_fully_qualified() {
            return;
        }

        let class_name_bytes = mago_bytes::trim_start_byte(identifier.value(), b'\\');
        let short_name = class_name_bytes.rsplit(|&b| b == b'\\').next().unwrap_or(class_name_bytes);
        let fqn_span = identifier.span();

        let resolution = ctx.import_name(class_name_bytes);

        let class_name = mago_bytes::BytesDisplay(class_name_bytes);
        let short_name_display = mago_bytes::BytesDisplay(short_name);

        let (title, help) = match &resolution {
            Some(res) if res.is_already_available() && res.local_name.as_bytes() != short_name => (
                "Fully-qualified class-like reference can be replaced with an existing alias.",
                format!("`{class_name}` is already imported as `{}`; replace the reference with it.", res.local_name),
            ),
            Some(res) if res.is_already_available() => (
                "Fully-qualified class-like reference is already in scope.",
                format!("`{class_name}` is already reachable as `{}`; drop the leading `\\`.", res.local_name),
            ),
            Some(_) => (
                "Fully-qualified class-like reference detected.",
                format!("Add `use {class_name};` and reference `{short_name_display}` directly."),
            ),
            None => (
                "Fully-qualified class-like reference detected.",
                format!("Import `{class_name}` manually with an alias to avoid conflicts with existing names."),
            ),
        };

        let issue = Issue::new(self.cfg.level, title)
            .with_code(self.meta.code)
            .with_annotation(
                Annotation::primary(fqn_span)
                    .with_message(format!("The reference to `\\{class_name}` uses a fully-qualified name")),
            )
            .with_note("Fully-qualified class-like references bypass the import system, making it harder to see which classes, interfaces, traits, and enums a file depends on.")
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

impl LintRule for NoFullyQualifiedGlobalClassLikeRule {
    type Config = NoFullyQualifiedGlobalClassLikeConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "No Fully Qualified Global Class-Like",
            code: "no-fully-qualified-global-class-like",
            description: indoc! {"
                Disallows fully-qualified class-like references that could be imported instead.

                Instead of using the backslash prefix (e.g., `new \\DateTime()` or `\\Exception`
                in a type hint), prefer an explicit `use` import statement. This improves
                readability and keeps imports centralized at the top of the file.
            "},
            good_example: indoc! {r#"
                <?php

                namespace App;

                use DateTime;
                use Exception;

                $dt = new DateTime();

                function foo(DateTime $dt): Exception {}
            "#},
            bad_example: indoc! {r#"
                <?php

                namespace App;

                $dt = new \DateTime();

                function foo(\DateTime $dt): \Exception {}
            "#},
            category: Category::Consistency,
            requirements: RuleRequirements::None,
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[
            NodeKind::Attribute,
            NodeKind::Binary,
            NodeKind::ClassConstantAccess,
            NodeKind::Extends,
            NodeKind::Hint,
            NodeKind::Implements,
            NodeKind::Instantiation,
            NodeKind::StaticMethodCall,
            NodeKind::StaticMethodPartialApplication,
            NodeKind::StaticPropertyAccess,
            NodeKind::TraitUse,
        ];

        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        match node {
            Node::Attribute(attribute) => {
                self.report_if_fq(ctx, attribute.name);
            }
            Node::Extends(extends) => {
                for identifier in extends.types.iter() {
                    self.report_if_fq(ctx, *identifier);
                }
            }
            Node::Implements(implements) => {
                for identifier in implements.types.iter() {
                    self.report_if_fq(ctx, *identifier);
                }
            }
            Node::Hint(Hint::Identifier(identifier)) => {
                self.report_if_fq(ctx, *identifier);
            }
            Node::TraitUse(trait_use) => {
                for identifier in trait_use.trait_names.iter() {
                    self.report_if_fq(ctx, *identifier);
                }
            }
            _ => {
                let class_expression = match node {
                    Node::Instantiation(instantiation) => instantiation.class,
                    Node::StaticMethodCall(call) => call.class,
                    Node::StaticMethodPartialApplication(application) => application.class,
                    Node::StaticPropertyAccess(access) => access.class,
                    Node::ClassConstantAccess(access) => access.class,
                    Node::Binary(binary) if matches!(binary.operator, BinaryOperator::Instanceof(_)) => binary.rhs,
                    _ => return,
                };

                let Expression::Identifier(identifier) = class_expression else {
                    return;
                };

                self.report_if_fq(ctx, *identifier);
            }
        }
    }
}
