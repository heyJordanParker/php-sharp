use indoc::indoc;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_syntax::cst::Call;
use mago_syntax::cst::Descend;
use mago_syntax::cst::Expression;
use mago_syntax::cst::ExpressionStatement;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;
use mago_syntax::cst::Statement;

use crate::category::Category;
use crate::context::LintContext;
use crate::requirements::RuleRequirements;
use crate::rule::Config;
use crate::rule::LintRule;
use crate::rule::utils::call::function_call_matches;
use crate::rule_meta::RuleMeta;
use crate::settings::RuleSettings;

#[derive(Debug, Clone)]
pub struct NoSideEffectsWithDeclarationsRule {
    meta: &'static RuleMeta,
    cfg: NoSideEffectsWithDeclarationsConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct NoSideEffectsWithDeclarationsConfig {
    pub level: Level,
    /// When true, conditional declarations (`if (...) { class Foo {} }`)
    /// are allowed alongside declarations. This covers the common pattern
    /// of polyfilling a class depending on an extension or PHP version.
    pub allow_conditional_declarations: bool,
    /// When true, top-level `class_alias(...)` calls are allowed alongside
    /// declarations.
    pub allow_class_alias: bool,
    /// When true, top-level `class_exists(...)` calls are allowed alongside
    /// declarations. This is commonly used to trigger autoloading/preloading.
    pub allow_class_exists: bool,
}

impl Default for NoSideEffectsWithDeclarationsConfig {
    fn default() -> Self {
        Self {
            level: Level::Warning,
            allow_conditional_declarations: true,
            allow_class_alias: true,
            allow_class_exists: true,
        }
    }
}

impl Config for NoSideEffectsWithDeclarationsConfig {
    fn default_enabled() -> bool {
        false
    }

    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for NoSideEffectsWithDeclarationsRule {
    type Config = NoSideEffectsWithDeclarationsConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "No Mixed Declarations And Side Effects",
            code: "no-side-effects-with-declarations",
            description: indoc! {"
                Enforces that a PHP file either declares symbols (classes, functions,
                constants, interfaces, traits, enums) or causes side-effects, but not
                both.

                Side-effects include `echo`, `print`, top-level function calls,
                assignments, `include`/`require` statements, and any other executable
                code outside of a symbol declaration.

                This follows the PSR-1 basic coding standard: files SHOULD either
                declare symbols or execute logic, but SHOULD NOT do both.
            "},
            good_example: indoc! {r#"
                <?php

                namespace App;

                class UserManager
                {
                    public function find(int $id): ?User
                    {
                        return null;
                    }
                }
            "#},
            bad_example: indoc! {r#"
                <?php

                echo 'Loading utility file...';

                class StringHelper
                {
                    public static function slugify(string $input): string
                    {
                        return '';
                    }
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

        let mut declarations = Vec::new();
        let mut side_effects = Vec::new();
        let context: &LintContext<'_, 'arena> = ctx;
        Node::Program(program).for_each_descendant(|node| match node {
            Node::Statement(statement) => {
                match statement {
                    _ if statement.is_declaration()
                        && !matches!(statement, Statement::Declare(_) | Statement::Namespace(_)) =>
                    {
                        declarations.push(statement.span());
                    }
                    Statement::OpeningTag(_)
                    | Statement::ClosingTag(_)
                    | Statement::Use(_)
                    | Statement::Declare(_)
                    | Statement::Namespace(_)
                    | Statement::Block(_)
                    | Statement::Noop(_) => {}
                    Statement::If(_) if self.cfg.allow_conditional_declarations => {}
                    Statement::Expression(expr_stmt) if self.is_allowed_expression(expr_stmt, context) => {}
                    _ => {
                        side_effects.push(statement.span());
                    }
                }

                Descend::Yes
            }
            // Stop descent into symbol bodies; we only care about top-level statements.
            Node::Class(_)
            | Node::Interface(_)
            | Node::Trait(_)
            | Node::Enum(_)
            | Node::Function(_)
            | Node::Closure(_)
            | Node::ArrowFunction(_)
            | Node::AnonymousClass(_) => Descend::No,
            _ => Descend::Yes,
        });

        if declarations.is_empty() || side_effects.is_empty() {
            return;
        }

        let first_declaration = declarations[0];
        let first_side_effect = side_effects[0];

        let mut issue = Issue::new(self.cfg.level(), "File mixes symbol declarations and side-effects.")
            .with_code(self.meta.code)
            .with_annotation(Annotation::primary(first_side_effect).with_message("Side-effect here"))
            .with_annotation(Annotation::secondary(first_declaration).with_message("Declaration here"));

        for &span in declarations.iter().skip(1) {
            issue = issue.with_annotation(Annotation::secondary(span).with_message("Declaration here"));
        }

        for &span in side_effects.iter().skip(1) {
            issue = issue.with_annotation(Annotation::secondary(span).with_message("Side-effect here"));
        }

        issue = issue
            .with_note(
                "Files should either declare symbols (classes, functions, constants) or cause side-effects, but not both.",
            )
            .with_help("Move the side-effects into a separate file (e.g. a bootstrap or entry-point script).");

        ctx.collector.report(issue);
    }
}

impl NoSideEffectsWithDeclarationsRule {
    fn is_allowed_expression<'arena>(
        &self,
        expr_stmt: &ExpressionStatement<'arena>,
        ctx: &LintContext<'_, 'arena>,
    ) -> bool {
        let Expression::Call(Call::Function(function_call)) = &expr_stmt.expression else {
            return false;
        };

        (self.cfg.allow_class_alias && function_call_matches(ctx, function_call, "class_alias"))
            || (self.cfg.allow_class_exists && function_call_matches(ctx, function_call, "class_exists"))
    }
}
