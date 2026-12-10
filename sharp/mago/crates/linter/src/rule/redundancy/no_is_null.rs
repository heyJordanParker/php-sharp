use indoc::indoc;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_syntax::cst::Argument;
use mago_syntax::cst::FunctionCall;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_text_edit::TextEdit;

use crate::category::Category;
use crate::context::LintContext;
use crate::requirements::RuleRequirements;
use crate::rule::Config;
use crate::rule::LintRule;
use crate::rule::utils::call::function_call_matches;
use crate::rule_meta::RuleMeta;
use crate::settings::RuleSettings;

#[derive(Debug, Clone)]
pub struct NoIsNullRule {
    meta: &'static RuleMeta,
    cfg: NoIsNullConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct NoIsNullConfig {
    pub level: Level,
}

impl Default for NoIsNullConfig {
    fn default() -> Self {
        Self { level: Level::Note }
    }
}

impl Config for NoIsNullConfig {
    fn default_enabled() -> bool {
        false
    }

    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for NoIsNullRule {
    type Config = NoIsNullConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "No Is Null",
            code: "no-is-null",
            description: indoc! {"
                Detects usage of the `is_null()` function and suggests using a strict `=== null` comparison instead.

                The `is_null()` function is redundant because `=== null` achieves the same result with clearer intent
                and without the overhead of a function call.
            "},
            good_example: indoc! {r"
                <?php

                if ($value === null) {
                    // ...
                }
            "},
            bad_example: indoc! {r"
                <?php

                if (is_null($value)) {
                    // ...
                }
            "},
            category: Category::Redundancy,
            requirements: RuleRequirements::None,
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::FunctionCall];

        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        let Node::FunctionCall(function_call) = node else {
            return;
        };

        if !function_call_matches(ctx, function_call, "is_null") {
            return;
        }

        let context = surrounding_context(ctx, function_call);

        let (title, help) = if context.negated {
            ("Use `!== null` instead of `!is_null()`.", "Replace with a strict `!== null` comparison.")
        } else {
            ("Use `=== null` instead of `is_null()`.", "Replace with a strict `=== null` comparison.")
        };

        let annotation_message = if context.negated { "`!is_null()` is redundant" } else { "`is_null()` is redundant" };

        let issue = Issue::new(self.cfg.level(), title)
            .with_code(self.meta.code)
            .with_annotation(Annotation::primary(context.span).with_message(annotation_message))
            .with_help(help);

        // Only fix single-argument calls without spread.
        let arguments = &function_call.argument_list.arguments;
        if arguments.len() != 1 {
            ctx.collector.report(issue);

            return;
        }

        // Don't auto-fix spread arguments like is_null(...$v).
        if let Some(Argument::Positional(positional)) = arguments.first()
            && positional.ellipsis.is_some()
        {
            ctx.collector.report(issue);

            return;
        }

        ctx.collector.propose(issue, |edits| {
            let arg_text =
                mago_bytes::BytesDisplay(&ctx.source_file.contents()[arguments[0].value().span().to_range_usize()]);
            let operator = if context.negated { "!==" } else { "===" };
            edits.push(TextEdit::replace(context.span, format!("null {operator} {arg_text}")));
        });
    }
}

struct SurroundingContext {
    /// Span to replace: covers the call plus any surrounding `!`s and redundant
    /// parens that exist purely to wrap our expression.
    span: mago_span::Span,
    /// `true` when an odd number of `!` operators wrap the call.
    negated: bool,
}

/// Walk up from the `is_null(...)` call collecting consecutive `!` operators
/// and the redundant parens between them, so the fix can consume the whole run
/// in one edit and pick `===` vs `!==` from the parity.
fn surrounding_context<'arena>(
    ctx: &LintContext<'_, 'arena>,
    function_call: &'arena FunctionCall<'arena>,
) -> SurroundingContext {
    let mut span = function_call.span();
    let mut negated = false;
    let mut n = 0;

    while let Some(parent) = ctx.get_nth_parent(n) {
        match parent {
            Node::Expression(_) | Node::Call(_) => {
                n += 1;
            }
            Node::Parenthesized(parenthesized) => {
                span = parenthesized.span();
                n += 1;
            }
            Node::UnaryPrefix(unary) if matches!(unary.operator, UnaryPrefixOperator::Not(_)) => {
                span = unary.span();
                negated = !negated;
                n += 1;
            }
            _ => break,
        }
    }

    SurroundingContext { span, negated }
}
