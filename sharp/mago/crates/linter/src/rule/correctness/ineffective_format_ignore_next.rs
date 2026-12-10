use indoc::indoc;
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

/// Markers that indicate the next statement should be ignored.
const IGNORE_NEXT_MARKERS: [&str; 2] = ["@mago-format-ignore-next", "@mago-formatter-ignore-next"];

#[derive(Debug, Clone)]
pub struct IneffectiveFormatIgnoreNextRule {
    meta: &'static RuleMeta,
    cfg: IneffectiveFormatIgnoreNextConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct IneffectiveFormatIgnoreNextConfig {
    pub level: Level,
}

impl Default for IneffectiveFormatIgnoreNextConfig {
    fn default() -> Self {
        Self { level: Level::Warning }
    }
}

impl Config for IneffectiveFormatIgnoreNextConfig {
    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for IneffectiveFormatIgnoreNextRule {
    type Config = IneffectiveFormatIgnoreNextConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "Ineffective Format Ignore Next",
            code: "ineffective-format-ignore-next",
            description: indoc! {"
                Detects `@mago-format-ignore-next` markers that will have no effect.

                The formatter's ignore-next marker works at the statement level. When a
                marker is placed inside an expression (like function call arguments,
                array elements, or other non-statement contexts), it will not affect
                the formatter's output.

                To effectively ignore the next statement, place the marker immediately
                before a complete statement at the top level of a block or file.
            "},
            good_example: indoc! {r#"
                <?php

                // This works - marker is before a statement
                // @mago-format-ignore-next
                const GRID = [
                  [1, 2, 3], [1, 2, ], [0,    0],
                ];

                foo();
            "#},
            bad_example: indoc! {r#"
                <?php

                // This doesn't work - marker is inside an array literal
                $arr = [ // @mago-format-ignore-next
                    1,
                    2,
                ];
            "#},
            category: Category::Correctness,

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

        // Build ignore-next markers from comments
        let mut markers = build_ignore_next_markers(program);

        if markers.is_empty() {
            return;
        }

        // Walk the CST to mark markers as used when they have a statement following
        Node::Program(program).for_each_descendant(|node| {
            match node {
                Node::Statement(statement) => mark_used(&mut markers, statement.span().start_offset()),
                Node::ClassLikeMember(member) => mark_used(&mut markers, member.span().start_offset()),
                _ => {}
            }

            Descend::Yes
        });

        // Report any markers that weren't used
        for marker in markers {
            if !marker.used {
                let issue = Issue::new(self.cfg.level(), "This format-ignore-next marker has no effect.")
                    .with_code(self.meta.code)
                    .with_annotation(
                        Annotation::primary(marker.marker_span)
                            .with_message("This marker is inside an expression, not before a statement."),
                    )
                    .with_note(
                        "Format-ignore-next markers only work at the statement level. \
                     Markers placed inside expressions (like array literals) will be ignored.",
                    )
                    .with_help("Move the marker to appear immediately before a complete statement.");

                ctx.collector.report(issue);
            }
        }
    }
}

/// Represents an ignore-next marker with its span and whether it's been used.
struct IgnoreNextMarker {
    /// The span of the marker comment.
    marker_span: Span,
    /// Whether this marker has a statement immediately following it.
    used: bool,
}

/// Builds ignore-next markers from comments in the program.
fn build_ignore_next_markers(program: &mago_syntax::cst::Program<'_>) -> Vec<IgnoreNextMarker> {
    let mut markers = Vec::new();

    for trivia in program.trivia.iter() {
        if !trivia.kind.is_comment() {
            continue;
        }

        if IGNORE_NEXT_MARKERS.iter().any(|m| memchr::memmem::find(trivia.value, m.as_bytes()).is_some()) {
            markers.push(IgnoreNextMarker { marker_span: trivia.span, used: false });
        }
    }

    markers
}

/// Marks used the first unused marker that ends before a statement or class member starting at `start`.
fn mark_used(markers: &mut [IgnoreNextMarker], start: u32) {
    for marker in markers.iter_mut() {
        if !marker.used && start > marker.marker_span.end_offset() {
            marker.used = true;
            break;
        }
    }
}
