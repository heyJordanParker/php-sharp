use indoc::indoc;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;
use mago_syntax::cst::StringPart;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::Variable;

use crate::category::Category;
use crate::context::LintContext;
use crate::integration::Integration;
use crate::requirements::RuleRequirements;
use crate::rule::Config;
use crate::rule::LintRule;
use crate::rule::utils::call::function_call_matches_any;
use crate::rule::utils::call::method_name_matches_any;
use crate::rule_meta::RuleMeta;
use crate::settings::RuleSettings;

const QUERY_METHODS: &[&str] = &["query", "get_var", "get_col", "get_row", "get_results", "prepare"];

const SAFE_ESCAPING_FUNCTIONS: &[&str] = &["absint", "intval", "floatval"];

const FORMATTING_FUNCTIONS: &[&str] = &["sprintf", "vsprintf", "wp_sprintf", "implode", "join"];

#[derive(Debug, Clone)]
pub struct PreparedSqlRule {
    meta: &'static RuleMeta,
    cfg: PreparedSqlConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct PreparedSqlConfig {
    pub level: Level,
}

impl Default for PreparedSqlConfig {
    fn default() -> Self {
        Self { level: Level::Error }
    }
}

impl Config for PreparedSqlConfig {
    fn default_enabled() -> bool {
        false
    }

    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for PreparedSqlRule {
    type Config = PreparedSqlConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "Prepared SQL",
            code: "prepared-sql",
            description: indoc! {"
                Detects `$wpdb` query method calls where the SQL string contains variables
                not passed through `$wpdb->prepare()`.

                All dynamic values in SQL queries must use `$wpdb->prepare()` with placeholders
                to prevent SQL injection vulnerabilities. Only literal strings and `$wpdb` table
                properties (e.g. `$wpdb->posts`) are safe without preparation.
            "},
            good_example: indoc! {r#"
                <?php

                $wpdb->query($wpdb->prepare("DELETE FROM {$wpdb->posts} WHERE ID = %d", $post_id));
            "#},
            bad_example: indoc! {r#"
                <?php

                $wpdb->query("DELETE FROM {$wpdb->posts} WHERE ID = $post_id");
            "#},
            category: Category::Security,
            requirements: RuleRequirements::Integration(Integration::WordPress),
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::MethodCall];

        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        let Node::MethodCall(method_call) = node else {
            return;
        };

        if !is_wpdb_variable(method_call.object) {
            return;
        }

        let Some(matched_method) = method_name_matches_any(method_call, QUERY_METHODS) else {
            return;
        };

        let Some(sql_expr) = method_call
            .argument_list
            .arguments
            .iter()
            .find_map(|arg| match arg {
                Argument::Named(named) if named.name.value.eq_ignore_ascii_case(b"query") => Some(named.value),
                _ => None,
            })
            .or_else(|| {
                method_call.argument_list.arguments.first().and_then(|arg| match arg {
                    Argument::Positional(arg) => Some(arg.value),
                    Argument::Named(_) => None,
                })
            })
        else {
            return;
        };

        if !matched_method.eq_ignore_ascii_case("prepare") && is_wpdb_prepare_call(sql_expr) {
            return;
        }

        if !contains_unsafe_variables(ctx, sql_expr) {
            return;
        }

        let issue = Issue::new(self.cfg.level(), "SQL query contains variables not passed through `$wpdb->prepare()`")
            .with_code(self.meta.code)
            .with_annotation(
                Annotation::primary(method_call.span()).with_message("Unprepared SQL query with dynamic values"),
            )
            .with_note(
                "Dynamic values in SQL queries must use `$wpdb->prepare()` with placeholders to prevent SQL injection.",
            )
            .with_help("Use `$wpdb->prepare()` with `%s`, `%d`, or `%f` placeholders for dynamic values.");

        ctx.collector.report(issue);
    }
}

fn is_wpdb_variable(expr: &Expression) -> bool {
    matches!(expr, Expression::Variable(Variable::Direct(var)) if var.name == b"$wpdb")
}

fn is_wpdb_prepare_call(expr: &Expression) -> bool {
    if let Expression::Call(Call::Method(method_call)) = expr
        && is_wpdb_variable(method_call.object)
        && let ClassLikeMemberSelector::Identifier(ident) = &method_call.method
    {
        ident.value.eq_ignore_ascii_case(b"prepare")
    } else {
        false
    }
}

fn contains_unsafe_variables(ctx: &LintContext<'_, '_>, expr: &Expression) -> bool {
    match expr {
        Expression::Literal(_) => false,
        Expression::CompositeString(composite_string) => {
            for part in composite_string.parts() {
                match part {
                    StringPart::Literal(_) => {}
                    StringPart::Expression(expr) => {
                        if contains_unsafe_variables(ctx, expr) {
                            return true;
                        }
                    }
                    StringPart::BracedExpression(braced) => {
                        if contains_unsafe_variables(ctx, braced.expression) {
                            return true;
                        }
                    }
                }
            }

            false
        }
        Expression::Binary(binary) if matches!(binary.operator, BinaryOperator::StringConcat(_)) => {
            contains_unsafe_variables(ctx, binary.lhs) || contains_unsafe_variables(ctx, binary.rhs)
        }
        _ if is_wpdb_prepare_call(expr) => false,
        Expression::Call(Call::Function(function_call))
            if function_call_matches_any(ctx, function_call, FORMATTING_FUNCTIONS).is_some() =>
        {
            for arg in &function_call.argument_list.arguments {
                let arg_expr = match arg {
                    Argument::Positional(pos) => pos.value,
                    Argument::Named(named) => named.value,
                };
                if contains_unsafe_variables(ctx, arg_expr) {
                    return true;
                }
            }
            false
        }
        Expression::Call(Call::Function(function_call)) => {
            function_call_matches_any(ctx, function_call, SAFE_ESCAPING_FUNCTIONS).is_none()
        }
        Expression::UnaryPrefix(unary)
            if matches!(
                unary.operator,
                UnaryPrefixOperator::IntCast(..)
                    | UnaryPrefixOperator::IntegerCast(..)
                    | UnaryPrefixOperator::FloatCast(..)
                    | UnaryPrefixOperator::DoubleCast(..)
                    | UnaryPrefixOperator::RealCast(..)
                    | UnaryPrefixOperator::BoolCast(..)
                    | UnaryPrefixOperator::BooleanCast(..)
            ) =>
        {
            false
        }
        Expression::UnaryPrefix(unary)
            if matches!(unary.operator, UnaryPrefixOperator::ErrorControl(_) | UnaryPrefixOperator::Reference(_)) =>
        {
            contains_unsafe_variables(ctx, unary.operand)
        }
        Expression::Parenthesized(paren) => contains_unsafe_variables(ctx, paren.expression),
        _ if is_static_wpdb_property(expr) => false,
        _ => true,
    }
}

fn is_static_wpdb_property(expr: &Expression) -> bool {
    match expr {
        Expression::Access(Access::Property(pa)) => {
            is_wpdb_variable(pa.object) && matches!(pa.property, ClassLikeMemberSelector::Identifier(_))
        }
        Expression::Access(Access::NullSafeProperty(pa)) => {
            is_wpdb_variable(pa.object) && matches!(pa.property, ClassLikeMemberSelector::Identifier(_))
        }
        _ => false,
    }
}
