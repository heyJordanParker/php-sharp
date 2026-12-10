use indoc::indoc;
use mago_hash::HashMap;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::Span;
use mago_syntax::cst::*;

use crate::category::Category;
use crate::context::LintContext;
use crate::requirements::RuleRequirements;
use crate::rule::Config;
use crate::rule::LintRule;
use crate::rule_meta::RuleMeta;
use crate::settings::RuleSettings;

#[derive(Debug, Clone)]
pub struct NoParameterShadowingRule {
    meta: &'static RuleMeta,
    cfg: NoParameterShadowingConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct NoParameterShadowingConfig {
    pub level: Level,
}

impl Default for NoParameterShadowingConfig {
    fn default() -> Self {
        Self { level: Level::Warning }
    }
}

impl Config for NoParameterShadowingConfig {
    fn default_enabled() -> bool {
        false
    }

    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for NoParameterShadowingRule {
    type Config = NoParameterShadowingConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "No Parameter Shadowing",
            code: "no-parameter-shadowing",
            description: indoc! {"
                Detects when a function or method parameter is shadowed by a loop variable,
                a catch variable, or a `global`/`static` declaration, making the original
                parameter value inaccessible.
            "},
            good_example: indoc! {r"
                <?php

                function read(array $domains, array $locales): void
                {
                    $translations = getTranslations($domains, $locales);

                    foreach ($translations as $namespace => $namespaceLocales) {
                        // $locales is still accessible
                    }
                }
            "},
            bad_example: indoc! {r"
                <?php

                function read(array $domains, array $locales): void
                {
                    $translations = getTranslations($domains, $locales);

                    foreach ($translations as $namespace => $locales) {
                        // $locales now refers to the loop value, original argument is lost
                    }
                }
            "},
            category: Category::BestPractices,
            requirements: RuleRequirements::None,
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::Function, NodeKind::Method, NodeKind::Closure];

        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        let (parameter_list, body) = match node {
            Node::Function(Function { parameter_list, body, .. }) => (parameter_list, body),
            Node::Method(Method { parameter_list, body: MethodBody::Concrete(body), .. }) => (parameter_list, body),
            Node::Closure(Closure { parameter_list, body, .. }) => (parameter_list, body),
            _ => return,
        };

        if parameter_list.parameters.is_empty() {
            return;
        }

        let params: HashMap<&[u8], Span> =
            parameter_list.parameters.iter().map(|p| (p.variable.name, p.variable.span)).collect();

        let mut shadows: HashMap<&[u8], Vec<Span>> = HashMap::default();
        let mut shadowed = |name: &'arena [u8], span: Span| {
            if params.contains_key(name) {
                shadows.entry(name).or_default().push(span);
            }
        };

        Node::Block(body).for_each_descendant(|node| match node {
            Node::Foreach(foreach) => {
                match &foreach.target {
                    ForeachTarget::Value(v) => shadowed_by_expression(v.value, &mut shadowed),
                    ForeachTarget::KeyValue(kv) => {
                        shadowed_by_expression(kv.key, &mut shadowed);
                        shadowed_by_expression(kv.value, &mut shadowed);
                    }
                }

                Descend::Yes
            }
            Node::TryCatchClause(clause) => {
                if let Some(var) = &clause.variable {
                    shadowed(var.name, var.span);
                }

                Descend::Yes
            }
            Node::Global(global) => {
                for variable in global.variables.iter() {
                    if let Variable::Direct(var) = variable {
                        shadowed(var.name, var.span);
                    }
                }

                Descend::Yes
            }
            Node::Static(r#static) => {
                for item in r#static.items.iter() {
                    let var = item.variable();
                    shadowed(var.name, var.span);
                }

                Descend::Yes
            }
            // Don't descend into nested function-like scopes — they have their own parameters.
            Node::Function(_) | Node::Closure(_) | Node::Method(_) | Node::ArrowFunction(_) | Node::PropertyHook(_) => {
                Descend::No
            }
            _ => Descend::Yes,
        });

        for (param_name, shadow_spans) in &shadows {
            let param_span = params[param_name];
            let name_display = mago_bytes::BytesDisplay(param_name);

            let mut issue = Issue::new(
                self.cfg.level(),
                format!("Parameter `{name_display}` is shadowed by a loop, catch, `global`, or `static` variable."),
            )
            .with_code(self.meta.code)
            .with_annotation(
                Annotation::primary(param_span)
                    .with_message(format!("`{name_display}` is defined as a parameter here")),
            );

            for shadow_span in shadow_spans {
                issue = issue.with_annotation(
                    Annotation::secondary(*shadow_span)
                        .with_message(format!("`{name_display}` is overwritten here, shadowing the parameter")),
                );
            }

            issue = issue
                .with_note(
                    "Reusing a parameter name as a loop, catch, `global`, or `static` variable makes the original value inaccessible.",
                )
                .with_help(format!("Rename the variable to avoid shadowing the `{name_display}` parameter."));

            ctx.collector.report(issue);
        }
    }
}

fn shadowed_by_expression<'arena>(expr: &Expression<'arena>, shadowed: &mut impl FnMut(&'arena [u8], Span)) {
    if let Expression::Variable(Variable::Direct(var)) = expr {
        shadowed(var.name, var.span);
    }
}
