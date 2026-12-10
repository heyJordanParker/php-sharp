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
use mago_syntax::cst::Program;

use crate::category::Category;
use crate::context::LintContext;
use crate::requirements::RuleRequirements;
use crate::rule::Config;
use crate::rule::LintRule;
use crate::rule_meta::RuleMeta;
use crate::settings::RuleSettings;

/// Markers that indicate the start of an unformatted region.
const IGNORE_START_MARKERS: [&str; 2] = ["@mago-format-ignore-start", "@mago-formatter-ignore-start"];

/// Markers that indicate the end of an unformatted region.
const IGNORE_END_MARKERS: [&str; 2] = ["@mago-format-ignore-end", "@mago-formatter-ignore-end"];

#[derive(Debug, Clone)]
pub struct IneffectiveFormatIgnoreRegionRule {
    meta: &'static RuleMeta,
    cfg: IneffectiveFormatIgnoreRegionConfig,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct IneffectiveFormatIgnoreRegionConfig {
    pub level: Level,
}

impl Default for IneffectiveFormatIgnoreRegionConfig {
    fn default() -> Self {
        Self { level: Level::Warning }
    }
}

impl Config for IneffectiveFormatIgnoreRegionConfig {
    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for IneffectiveFormatIgnoreRegionRule {
    type Config = IneffectiveFormatIgnoreRegionConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "Ineffective Format Ignore Region",
            code: "ineffective-format-ignore-region",
            description: indoc! {"
                Detects `@mago-format-ignore-start` markers that will have no effect.

                The formatter's ignore regions work at the statement level. When an
                ignore marker is placed inside an expression (like function call arguments,
                array elements, or other non-statement contexts), it will not affect
                the formatter's output.

                To effectively ignore a region, place the ignore markers between complete
                statements at the top level of a block or file.
            "},
            good_example: indoc! {r#"
                <?php

                // This works - markers are between statements
                // @mago-format-ignore-start
                $x = 1;  $y = 2;  // preserved as-is
                // @mago-format-ignore-end

                foo();
            "#},
            bad_example: indoc! {r#"
                <?php

                // This doesn't work - markers are inside a function call
                foo( // @mago-format-ignore-start
                    $x,
                    $y
                // @mago-format-ignore-end
                );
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

        // Build ignore regions from comments
        let mut regions = build_ignore_regions(program);

        if regions.is_empty() {
            return;
        }

        // Walk the CST to mark regions as used when they contain statement starts
        Node::Program(program).for_each_descendant(|node| {
            match node {
                Node::Statement(statement) => mark_used(&mut regions, statement.span().start_offset()),
                Node::ClassLikeMember(member) => mark_used(&mut regions, member.span().start_offset()),
                _ => {}
            }

            Descend::Yes
        });

        // Report any regions that weren't used
        for region in regions {
            if !region.used {
                let issue = Issue::new(self.cfg.level(), "This format-ignore region has no effect.")
                    .with_code(self.meta.code)
                    .with_annotation(
                        Annotation::primary(region.start_marker_span)
                            .with_message("This marker is inside an expression, not between statements."),
                    )
                    .with_note(
                        "Format-ignore regions only work at the statement level. \
                     Markers placed inside expressions (like function call arguments) will be ignored.",
                    )
                    .with_help("Move the markers to surround complete statements, not expressions within statements.");

                ctx.collector.report(issue);
            }
        }
    }
}

/// Represents an ignore region with its start marker span.
struct IgnoreRegion {
    /// The span of the start marker comment.
    start_marker_span: Span,
    /// Start offset of the region (beginning of the start comment).
    start: u32,
    /// End offset of the region (end of the end comment, or source length if no end).
    end: u32,
    /// Whether this region contains at least one statement start.
    used: bool,
}

/// Builds ignore regions from comments in the program.
fn build_ignore_regions(program: &Program<'_>) -> Vec<IgnoreRegion> {
    let mut regions = Vec::new();
    let mut current_start: Option<(Span, u32)> = None;
    let source_len = program.source_text.len() as u32;

    for trivia in program.trivia.iter() {
        if !trivia.kind.is_comment() {
            continue;
        }

        let has_start = IGNORE_START_MARKERS.iter().any(|m| memchr::memmem::find(trivia.value, m.as_bytes()).is_some());
        let has_end = IGNORE_END_MARKERS.iter().any(|m| memchr::memmem::find(trivia.value, m.as_bytes()).is_some());

        if has_start && current_start.is_none() {
            current_start = Some((trivia.span, trivia.span.start_offset()));
        } else if let Some((start_span, start_offset)) = current_start
            && has_end
        {
            regions.push(IgnoreRegion {
                start_marker_span: start_span,
                start: start_offset,
                end: trivia.span.end_offset(),
                used: false,
            });

            current_start = None;
        }
    }

    if let Some((start_span, start_offset)) = current_start {
        regions.push(IgnoreRegion { start_marker_span: start_span, start: start_offset, end: source_len, used: false });
    }

    regions
}

/// Marks used every region that holds `start`, the start of a statement or class member.
fn mark_used(regions: &mut [IgnoreRegion], start: u32) {
    for region in regions.iter_mut() {
        if start >= region.start && start < region.end {
            region.used = true;
        }
    }
}
