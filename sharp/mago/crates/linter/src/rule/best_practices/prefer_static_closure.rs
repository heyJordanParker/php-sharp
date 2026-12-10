use indoc::indoc;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;
use mago_syntax::cst::Variable;
use mago_text_edit::TextEdit;

use crate::category::Category;
use crate::context::LintContext;
use crate::requirements::RuleRequirements;
use crate::rule::Config;
use crate::rule::LintRule;
use crate::rule_meta::RuleMeta;
use crate::settings::RuleSettings;

#[derive(Debug, Clone)]
pub struct PreferStaticClosureRule {
    meta: &'static RuleMeta,
    cfg: PreferStaticClosureConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct PreferStaticClosureConfig {
    pub level: Level,
}

impl Default for PreferStaticClosureConfig {
    fn default() -> Self {
        Self { level: Level::Help }
    }
}

impl Config for PreferStaticClosureConfig {
    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for PreferStaticClosureRule {
    type Config = PreferStaticClosureConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "Prefer Static Closure",
            code: "prefer-static-closure",
            description: indoc! {"
                Suggests adding the `static` keyword to closures and arrow functions that don't use `$this`.

                Static closures don't bind `$this`, making them more memory-efficient and their intent clearer.
            "},
            good_example: indoc! {r"
                <?php

                class Foo {
                    public function bar() {
                        // Static closure - doesn't use $this
                        $fn = static fn($x) => $x * 2;

                        // Non-static - uses $this
                        $fn2 = fn() => $this->doSomething();

                        // Static function - doesn't use $this
                        $closure = static function($x) {
                            return $x * 2;
                        };
                    }
                }
            "},
            bad_example: indoc! {r"
                <?php

                class Foo {
                    public function bar() {
                        // Missing static - doesn't use $this
                        $fn = fn($x) => $x * 2;

                        // Missing static - doesn't use $this
                        $closure = function($x) {
                            return $x * 2;
                        };
                    }
                }
            "},
            category: Category::BestPractices,
            requirements: RuleRequirements::None,
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::Closure, NodeKind::ArrowFunction];
        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        // Must be inside a class to have $this available
        if ctx.scope.get_class_like_scope().is_none() {
            return;
        }

        match node {
            Node::Closure(closure) => {
                // Already static - skip
                if closure.r#static.is_some() {
                    return;
                }

                // Check if body needs $this binding (uses `$this` or `parent::`)
                if requires_this_binding(Node::Block(&closure.body)) {
                    return;
                }

                // `mago lint` skips PHP# files, the only ones with a closure without `function`.
                if let Some(function) = &closure.function {
                    self.report_issue(ctx, function.span(), "closure");
                }
            }
            Node::ArrowFunction(arrow) => {
                // Already static - skip
                if arrow.r#static.is_some() {
                    return;
                }

                // Check if expression needs $this binding (uses `$this` or `parent::`)
                if requires_this_binding(Node::Expression(arrow.expression)) {
                    return;
                }

                if let Some(r#fn) = &arrow.r#fn {
                    self.report_issue(ctx, r#fn.span(), "arrow function");
                }
            }
            _ => {}
        }
    }
}

impl PreferStaticClosureRule {
    fn report_issue(&self, ctx: &mut LintContext<'_, '_>, keyword_span: Span, kind: &str) {
        let issue =
            Issue::new(self.cfg.level(), format!("This {kind} does not use `$this` and should be declared static."))
                .with_code(self.meta.code)
                .with_annotation(
                    Annotation::primary(keyword_span).with_message(format!("add `static` before this {kind} keyword")),
                )
                .with_note("Static closures are more memory-efficient and make it clear that `$this` is not used.")
                .with_help(format!(
                    "Add the `static` keyword before `{}` to make this {} static.",
                    if kind == "closure" { "function" } else { "fn" },
                    kind
                ));

        ctx.collector.propose(issue, |edits| {
            // Insert "static " before the function/fn keyword
            edits.push(TextEdit::insert(keyword_span.start_offset(), "static "));
        });
    }
}

/// Returns `true` when the closure body needs `$this` to be bound, either because
/// it directly references `$this` or because it uses `parent::`.
fn requires_this_binding(root: Node<'_, '_>) -> bool {
    // Iterative traversal to avoid stack overflows on deeply nested ASTs.
    let mut stack = vec![root];

    while let Some(node) = stack.pop() {
        if let Node::Expression(Expression::Variable(Variable::Direct(var))) = node
            && var.name == b"$this"
        {
            return true;
        }

        if matches!(node, Node::Expression(Expression::Parent(_))) {
            return true;
        }

        // Don't recurse into anonymous classes or nested declarations (they have their own $this binding).
        // Note: Non-static closures and arrow functions inherit $this from their parent scope, so we DO recurse into them.
        match node {
            Node::Closure(closure) if closure.r#static.is_some() => continue,
            Node::ArrowFunction(arrow_function) if arrow_function.r#static.is_some() => continue,
            Node::AnonymousClass(_) => continue,
            other if other.is_declaration() => continue,
            _ => {}
        }

        node.visit_children(&mut |child| stack.push(child));
    }

    false
}
