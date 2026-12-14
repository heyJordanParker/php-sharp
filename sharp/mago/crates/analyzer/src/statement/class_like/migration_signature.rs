use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_names::MIGRATION;
use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_names::binding::Local;
use mago_names::binding::LocalKind;
use mago_names::binding::MethodParts;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::ConstantAccess;
use mago_syntax::cst::Expression;
use mago_syntax::cst::MethodCall;
use mago_syntax::walker::Walker;
use mago_text_edit::TextEdit;
use mago_word::word;

use crate::code::IssueCode;
use crate::context::Context;
use crate::statement::function_like::FunctionLikeBody;
use crate::utils::misc::unwrap_expression;

/// The old `import` line that a migration's `up(Database)` needed, which the fix swaps for the new type's.
const DATABASE_IMPORT: &str = "import Sharp.Data.Database;";

/// Proposes the fix for a migration written before `up` took a `MigrationBuilder`: a class that extends `Migration` and
/// declares `up(Database database)`. The fix takes a `MigrationBuilder` named `schema`, writes each `database.execute(x)`
/// as `schema.sql(x)`, and adds the empty `down` that undoes nothing, which the migration then fills in.
pub(crate) fn propose_migration_signature_fix<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    class_like: &ClassLikeMetadata,
    method: &MethodParts<'_, 'arena>,
    body: FunctionLikeBody<'_, 'arena>,
) {
    if !context.dialect.is_sharp()
        || method.name != b"up"
        || !context.codebase.class_extends(class_like.name, word(MIGRATION))
    {
        return;
    }
    let Some(parameter) = method.parameter_list.parameters.as_slice().first() else {
        return;
    };
    let Some(hint) = parameter.hint.as_ref() else {
        return;
    };
    let source = context.source_file.sharp_source();
    let written =
        source.get(hint.span().start_offset() as usize..hint.span().end_offset() as usize).unwrap_or_default();
    if written != b"Database" && written != b"Sharp.Data.Database" {
        return;
    }

    let mut uses = ParameterUses {
        local: Local { declaration: parameter.variable.span, kind: LocalKind::Parameter },
        resolved_names: context.resolved_names,
        reads: Vec::new(),
        executes: Vec::new(),
    };
    match body {
        FunctionLikeBody::Statements(statements, _) => {
            for statement in statements {
                ParameterWalker.walk_statement(statement, &mut uses);
            }
        }
        FunctionLikeBody::Expression(expression) | FunctionLikeBody::ExpressionStatement(expression) => {
            ParameterWalker.walk_expression(expression, &mut uses);
        }
        FunctionLikeBody::Law(_) => return,
    }

    let method_start = method.span.start_offset();
    let line_start = context
        .source_file
        .get_line_start_offset(context.source_file.line_number(method_start))
        .unwrap_or(method_start);
    let indent: String = context
        .source_file
        .sharp_source()
        .get(line_start as usize..method_start as usize)
        .unwrap_or_default()
        .iter()
        .take_while(|byte| byte.is_ascii_whitespace())
        .map(|byte| char::from(*byte))
        .collect();
    let import = find(context.source_file.sharp_source(), DATABASE_IMPORT.as_bytes());
    let issue = Issue::error(
        "A migration's `up` takes a `MigrationBuilder` and records its change, and its `down` records the undo.",
    )
    .with_annotation(Annotation::primary(parameter.span()).with_message("`up` takes a `Database` here"))
    .with_help("Take a `MigrationBuilder`, write `database.execute(x)` as `schema.sql(x)`, and add a `down`.");

    context.collector.propose_with_code(IssueCode::IncompatibleParameterType, issue, |edits| {
        edits.push(TextEdit::replace(hint.span().to_range(), "MigrationBuilder"));
        edits.push(TextEdit::replace(parameter.variable.span.to_range(), "schema"));
        for read in &uses.reads {
            edits.push(TextEdit::replace(read.to_range(), "schema"));
        }
        for execute in &uses.executes {
            edits.push(TextEdit::replace(execute.to_range(), "sql"));
        }
        edits.push(TextEdit::insert(
            method_start,
            format!("public override void down(MigrationBuilder schema)\n{indent}{{\n{indent}}}\n\n{indent}"),
        ));
        if let Some((start, end)) = import {
            edits.push(TextEdit::replace(start..end, "import Sharp.Data.MigrationBuilder;"));
        }
    });
}

/// The byte range of the first `needle` in `haystack`.
fn find(haystack: &[u8], needle: &[u8]) -> Option<(u32, u32)> {
    let start = haystack.windows(needle.len()).position(|window| window == needle)?;

    Some((u32::try_from(start).ok()?, u32::try_from(start + needle.len()).ok()?))
}

/// The reads of the `Database` parameter in a migration's `up`, and the names of its `execute` calls.
struct ParameterUses<'names, 'arena> {
    local: Local,
    resolved_names: &'names ResolvedNames<'arena>,
    reads: Vec<Span>,
    executes: Vec<Span>,
}

struct ParameterWalker;

impl<'ast, 'names, 'arena> Walker<'ast, 'arena, ParameterUses<'names, 'arena>> for ParameterWalker {
    fn walk_in_constant_access(&self, access: &'ast ConstantAccess<'arena>, uses: &mut ParameterUses<'names, 'arena>) {
        if uses.resolved_names.binding(&access.name) == Some(Binding::Local(uses.local)) {
            uses.reads.push(access.span());
        }
    }

    fn walk_in_method_call(&self, call: &'ast MethodCall<'arena>, uses: &mut ParameterUses<'names, 'arena>) {
        if let Expression::ConstantAccess(access) = unwrap_expression(call.object)
            && uses.resolved_names.binding(&access.name) == Some(Binding::Local(uses.local))
            && let ClassLikeMemberSelector::Identifier(name) = &call.method
            && name.value == b"execute"
        {
            uses.executes.push(name.span);
        }
    }
}
