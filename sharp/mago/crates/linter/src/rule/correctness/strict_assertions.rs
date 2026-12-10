use indoc::indoc;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;
use mago_text_edit::Safety;
use mago_text_edit::TextEdit;

use crate::category::Category;
use crate::context::LintContext;
use crate::integration::Integration;
use crate::requirements::RuleRequirements;
use crate::rule::Config;
use crate::rule::LintRule;
use crate::rule::utils::phpunit::find_all_assertion_references_in_method;
use crate::rule_meta::RuleMeta;
use crate::settings::RuleSettings;

const NON_STRICT_ASSERTIONS: [&[u8]; 4] =
    [b"assertAttributeEquals", b"assertAttributeNotEquals", b"assertEquals", b"assertNotEquals"];

#[derive(Debug, Clone)]
pub struct StrictAssertionsRule {
    meta: &'static RuleMeta,
    cfg: StrictAssertionsConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct StrictAssertionsConfig {
    pub level: Level,
}

impl Default for StrictAssertionsConfig {
    fn default() -> Self {
        Self { level: Level::Warning }
    }
}

impl Config for StrictAssertionsConfig {
    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for StrictAssertionsRule {
    type Config = StrictAssertionsConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "Strict Assertions",
            code: "strict-assertions",
            description: indoc! {"
                Detects non-strict assertions in test methods.
                Assertions should use strict comparison methods, such as `assertSame` or `assertNotSame`
                instead of `assertEquals` or `assertNotEquals`.
            "},
            good_example: indoc! {r"
                <?php

                declare(strict_types=1);

                use PHPUnit\Framework\TestCase;

                final class SomeTest extends TestCase
                {
                    public function testSomething(): void
                    {
                        $this->assertSame(42, 42);
                    }
                }
            "},
            bad_example: indoc! {r"
                <?php

                declare(strict_types=1);

                use PHPUnit\Framework\TestCase;

                final class SomeTest extends TestCase
                {
                    public function testSomething(): void
                    {
                        $this->assertEquals(42, 42);
                    }
                }
            "},
            category: Category::Correctness,
            requirements: RuleRequirements::Integration(Integration::PHPUnit),
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::Method];

        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        let Node::Method(method) = node else {
            return;
        };

        if !method.name.value.starts_with(b"test")
            || method.name.value.get(4).is_none_or(|&c| c != b'_' && !c.is_ascii_uppercase())
        {
            return;
        }

        for reference in find_all_assertion_references_in_method(method) {
            let ClassLikeMemberSelector::Identifier(identifier) = reference.get_selector() else {
                continue;
            };

            if !NON_STRICT_ASSERTIONS.contains(&identifier.value) {
                continue;
            }

            let Some(argument_list) = reference.get_argument_list() else {
                continue;
            };

            let is_attribute_assertion =
                identifier.value == b"assertAttributeEquals" || identifier.value == b"assertAttributeNotEquals";

            let should_flag = if is_attribute_assertion {
                argument_list.arguments.get(1).is_some_and(|arg| is_non_bool_or_null_scalar(arg.value()))
            } else {
                argument_list.arguments.first().is_some_and(|arg| is_non_bool_or_null_scalar(arg.value()))
                    || argument_list.arguments.get(1).is_some_and(|arg| is_non_bool_or_null_scalar(arg.value()))
            };

            if !should_flag {
                continue;
            }

            let Some(name_str) = std::str::from_utf8(identifier.value).ok() else { continue };
            let strict_name = name_str.replacen("Equals", "Same", 1);
            let name_display = mago_bytes::BytesDisplay(identifier.value);

            let issue = Issue::new(self.cfg.level(), "Use strict assertions in PHPUnit tests.")
                .with_code(self.meta.code)
                .with_annotation(
                    Annotation::primary(reference.span())
                        .with_message(format!("Non-strict assertion `{name_display}` is used here.")),
                )
                .with_help(format!(
                    "Replace `{name_display}` with `{strict_name}` to enforce strict comparisons in your tests.",
                ));

            ctx.collector.propose(issue, |edits| {
                edits.push(
                    TextEdit::replace(reference.get_selector().span(), strict_name)
                        .with_safety(Safety::PotentiallyUnsafe),
                );
            });
        }
    }
}

/// Checks if an expression is a scalar literal (null, bool, int, float, or string).
const fn is_non_bool_or_null_scalar(expr: &Expression<'_>) -> bool {
    matches!(
        expr,
        Expression::Literal(Literal::Integer(_) | Literal::Float(_) | Literal::String(_))
            | Expression::CompositeString(_)
    )
}
