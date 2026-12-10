use indoc::indoc;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::HasPosition;
use mago_span::HasSpan;
use mago_syntax::cst::Expression;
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
pub struct NoFullyQualifiedGlobalFunctionRule {
    meta: &'static RuleMeta,
    cfg: NoFullyQualifiedGlobalFunctionConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct NoFullyQualifiedGlobalFunctionConfig {
    pub level: Level,
    pub namespaced: bool,
}

impl Default for NoFullyQualifiedGlobalFunctionConfig {
    fn default() -> Self {
        Self { level: Level::Help, namespaced: false }
    }
}

impl Config for NoFullyQualifiedGlobalFunctionConfig {
    fn default_enabled() -> bool {
        false
    }

    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for NoFullyQualifiedGlobalFunctionRule {
    type Config = NoFullyQualifiedGlobalFunctionConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "No Fully Qualified Global Function",
            code: "no-fully-qualified-global-function",
            description: indoc! {"
                Disallows fully-qualified references to global functions that could be shortened or imported.

                Instead of using the backslash prefix (e.g., `\\strlen()`),
                prefer an explicit `use function` import statement. This improves
                readability and keeps imports centralized at the top of the file.
            "},
            good_example: indoc! {r#"
                <?php

                namespace App;

                use function strlen;

                $length = strlen("hello");
            "#},
            bad_example: indoc! {r#"
                <?php

                namespace App;

                $length = \strlen("hello");
            "#},
            category: Category::Consistency,
            requirements: RuleRequirements::None,
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::FunctionCall, NodeKind::FunctionPartialApplication];

        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        Self { meta: Self::meta(), cfg: settings.config }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        let identifier = match node {
            Node::FunctionCall(call) => {
                let Expression::Identifier(identifier) = call.function else {
                    return;
                };
                identifier
            }
            Node::FunctionPartialApplication(application) => {
                let Expression::Identifier(identifier) = application.function else {
                    return;
                };
                identifier
            }
            _ => return,
        };

        let (function_name_bytes, is_bare_call): (&[u8], bool) = if identifier.is_fully_qualified() {
            (mago_bytes::trim_start_byte(identifier.value(), b'\\'), false)
        } else if self.cfg.namespaced
            && !identifier.value().contains(&b'\\')
            && ctx.is_name_imported(&identifier.position())
        {
            let resolved = ctx.lookup_name(&identifier.position());
            let stripped = mago_bytes::trim_start_byte(resolved, b'\\');
            if !stripped.contains(&b'\\') {
                return;
            }

            (stripped, true)
        } else {
            return;
        };

        let short_name_bytes = function_name_bytes.rsplit(|&b| b == b'\\').next().unwrap_or(function_name_bytes);
        let fqn_span = identifier.span();
        let function_name = mago_bytes::BytesDisplay(function_name_bytes);
        let short_name = mago_bytes::BytesDisplay(short_name_bytes);

        let namespace_part: Option<&[u8]> = if self.cfg.namespaced {
            memchr::memrchr(b'\\', function_name_bytes).map(|i| &function_name_bytes[..i]).filter(|ns| !ns.is_empty())
        } else {
            None
        };

        let (resolution, replacement, use_statement_text) = match namespace_part {
            Some(ns_bytes) => {
                let ns_display = mago_bytes::BytesDisplay(ns_bytes);
                match ctx.import_name(ns_bytes) {
                    Some(res) => {
                        let replacement = format!("{}\\{short_name}", res.local_name);
                        let use_text = format!("use {ns_display};");
                        (Some(res), Some(replacement), use_text)
                    }
                    None => (None, None, format!("use {ns_display};")),
                }
            }
            None => match ctx.import_function(function_name_bytes) {
                Some(res) => {
                    let replacement = res.local_name.to_string();
                    let use_text = format!("use function {function_name};");
                    (Some(res), Some(replacement), use_text)
                }
                None => (None, None, format!("use function {function_name};")),
            },
        };

        let short_name_str = short_name.to_string();
        let (title, help) = match (is_bare_call, &resolution, replacement.as_deref()) {
            (true, Some(res), Some(rep)) if res.is_already_available() => (
                "`use function` import can be migrated to a namespace import.",
                format!(
                    "`{function_name}` is already reachable as `{rep}`; replace the call with it and drop the `use function` import."
                ),
            ),
            (true, _, _) => (
                "`use function` import can be migrated to a namespace import.",
                format!(
                    "Add `{use_statement_text}` and call `{}(...)`, then drop the `use function` import.",
                    replacement.as_deref().unwrap_or(&short_name_str)
                ),
            ),
            (false, Some(res), Some(rep)) if res.is_already_available() && rep != short_name_str => (
                "Fully-qualified function call can be replaced with an existing alias.",
                format!("`{function_name}` is already reachable as `{rep}`; replace the call with it."),
            ),
            (false, Some(res), _) if res.is_already_available() => (
                "Fully-qualified function call is already in scope.",
                format!("`{function_name}` is already reachable as `{short_name}`; drop the leading `\\`."),
            ),
            (false, _, _) => (
                "Fully-qualified function call detected.",
                format!(
                    "Add `{use_statement_text}` and call `{}(...)` directly.",
                    replacement.as_deref().unwrap_or(&short_name_str)
                ),
            ),
        };

        let annotation_message = if is_bare_call {
            format!("This call resolves to `\\{function_name}` via a `use function` import")
        } else {
            format!("The call to `\\{function_name}` uses a fully-qualified name")
        };

        let issue = Issue::new(self.cfg.level, title)
            .with_code(self.meta.code)
            .with_annotation(Annotation::primary(fqn_span).with_message(annotation_message))
            .with_note(if is_bare_call {
                "Grouping helpers under a single namespace import keeps related calls (`Str\\length`, `Str\\trim`, …) visibly clustered instead of scattered across `use function` lines."
            } else {
                "Fully-qualified function calls bypass the import system, making it harder to see which global functions a file depends on."
            })
            .with_help(help);

        let orphaned_use_span =
            if is_bare_call { ctx.take_sole_function_import_use_span(identifier.value()) } else { None };

        match (resolution, replacement) {
            (Some(resolution), Some(replacement)) => {
                ctx.collector.propose(issue, |edits| {
                    edits.push(TextEdit::replace(fqn_span, replacement));
                    if let Some(use_edit) = resolution.use_statement_edit {
                        edits.push(use_edit.with_safety(Safety::Safe));
                    }
                    if let Some(span) = orphaned_use_span {
                        edits.push(TextEdit::delete(span).with_safety(Safety::Safe));
                    }
                });
            }
            _ => {
                ctx.collector.report(issue);
            }
        }
    }
}
