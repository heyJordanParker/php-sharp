//! Spec section 34: what an `async` method may change after an `await`, and what a `synchronized` class may hand out.
//!
//! Another call can run at each `await`, so after one a method changes only objects no other call reaches. Four rules
//! refuse a program that could race:
//!
//! 1. After an `await`, a method changes no object a field reaches, unless its class is `synchronized`, and no object
//!    another object keeps and returned to it.
//! 2. A method that reads an object, awaits and then changes the same object is refused: the read and the change belong
//!    in one method of a `synchronized` class.
//! 3. A `synchronized` method does not run calls of its own class through `Async.parallel`.
//! 4. A `synchronized` method does not return a plain object it keeps in a field.

use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::this_field::is_this;
use mago_codex::this_field::local_name;
use mago_codex::this_field::root_local;
use mago_codex::this_field::this_field;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::union::TUnion;
use mago_database::markup::is_markup_name;
use mago_hash::HashMap;
use mago_names::ResolvedNames;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::Assignment;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::LocalDeclaration;
use mago_syntax::cst::LocalTarget;
use mago_syntax::cst::MethodCall;
use mago_syntax::cst::StaticMethodCall;
use mago_syntax::cst::UnaryPostfix;
use mago_syntax::cst::UnaryPrefix;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::walker::MutWalker;
use mago_text_edit::TextEdit;
use mago_word::Word;

use crate::artifacts::AnalysisArtifacts;
use crate::artifacts::CallTarget;
use crate::code::IssueCode;
use crate::context::Context;
use crate::context::block::BlockContext;
use crate::statement::function_like::FunctionLikeBody;

/// Checks the body of the method `method` against the four rules of spec section 34.
pub(crate) fn check_method<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &BlockContext<'ctx>,
    artifacts: &AnalysisArtifacts,
    method: &'ctx FunctionLikeMetadata,
    body: &FunctionLikeBody<'_, 'arena>,
) {
    if !context.dialect.is_sharp() || method.kind != mago_codex::metadata::function_like::FunctionLikeKind::Method {
        return;
    }
    let Some(class) = block_context.scope.get_class_like() else {
        return;
    };

    let mut findings = Vec::new();
    check_returned_object(context, class, method, &mut findings);
    if method.is_async {
        let mut safety = Safety {
            names: context.resolved_names,
            codebase: context.codebase,
            artifacts,
            source: context.source_file.sharp_source(),
            class,
            method_name: method_display(class, method),
            awaited: None,
            reads: Vec::new(),
            kept: HashMap::default(),
            changed: Vec::new(),
            findings: Vec::new(),
            lines: context.source_file,
        };
        match body {
            FunctionLikeBody::Statements(statements, _) => {
                for statement in *statements {
                    SafetyWalker.walk_statement(statement, &mut safety);
                }
            }
            FunctionLikeBody::Expression(expression) | FunctionLikeBody::ExpressionStatement(expression) => {
                SafetyWalker.walk_expression(expression, &mut safety);
            }
            FunctionLikeBody::Law(_) => {}
        }
        findings.append(&mut safety.findings);
    }

    // A refusal is one line that says what is wrong and what to write instead, as the other errors of spec section 34 are.
    for (code, mut issue) in findings {
        if let Some(help) = issue.help.take() {
            issue.message = format!("{} {help}", issue.message);
        }
        context.collector.report_with_code(code, issue);
    }
}

/// The name a method is written with in an error: its own, as `fetchOnce`.
fn method_display(_class: &ClassLikeMetadata, method: &FunctionLikeMetadata) -> String {
    method.original_name.to_string()
}

/// Whether `name` is a class whose objects no other call can change out of turn: a struct, an enum, a `synchronized`
/// class, or a class that is not a plain PHP# object at all.
fn is_shared_safely(codebase: &CodebaseMetadata, name: Word) -> bool {
    codebase.get_class_like(name).is_none_or(|class| {
        class.is_synchronized || class.flags.is_struct() || class.kind.is_enum() || !class.flags.is_sharp()
    })
}

/// The plain objects in `ty`: each object class that a call could change out of turn, for the name it is written with.
fn plain_objects(codebase: &CodebaseMetadata, ty: &TUnion) -> Vec<Word> {
    ty.types
        .iter()
        .filter_map(|atomic| match atomic {
            TAtomic::Object(TObject::Named(named)) if !named.is_readonly && !is_shared_safely(codebase, named.name) => {
                Some(named.name)
            }
            _ => None,
        })
        .collect()
}

type Finding = (IssueCode, Issue);

/// Rule 4, and the same rule for a method an interface declares: a method that returns an object it keeps in a field.
fn check_returned_object(
    context: &Context<'_, '_>,
    class: &ClassLikeMetadata,
    method: &FunctionLikeMetadata,
    findings: &mut Vec<Finding>,
) {
    let (Some(field), Some(returned)) = (method.kept_result, method.return_type_metadata.as_ref()) else {
        return;
    };
    let plain = plain_objects(context.codebase, &returned.type_union);
    let Some(object) = plain.first().copied() else {
        return;
    };
    let object_name = object_display(context.codebase, object);
    let class_name = object_display(context.codebase, class.name);
    let name_span = method.name_span.unwrap_or(method.span);
    let field_name = field.as_str().unwrap_or_default().trim_start_matches('$');

    if class.is_synchronized {
        findings.push((
            IssueCode::AsyncSharedState,
            Issue::error(format!(
                "`{class_name}.{}` returns `this.{field_name}`, a plain {object_name} it keeps in a field, so callers could change it outside their turn.",
                method.original_name
            ))
            .with_annotation(Annotation::primary(name_span).with_message("Returned here."))
            .with_help(format!("Return a struct or a copy, or make {object_name} synchronized.")),
        ));

        return;
    }

    if !method.is_async {
        return;
    }
    for interface in &class.all_parent_interfaces {
        let Some(declared) = context.codebase.get_class_like(*interface) else {
            continue;
        };
        if !declared.methods.contains(&class.method_key(method.original_name))
            && !declared.methods.contains(&method.name)
        {
            continue;
        }
        findings.push((
            IssueCode::AsyncSharedState,
            Issue::error(format!(
                "`{class_name}.{}` returns a {object_name} it keeps in `this.{field_name}`, and `{}.{}` gives its result to the caller.",
                method.original_name,
                declared.original_name,
                method.original_name
            ))
            .with_annotation(Annotation::primary(name_span).with_message("Returned here."))
            .with_help(format!("Return a copy, or make {object_name} synchronized.")),
        ));

        return;
    }
}

fn object_display(codebase: &CodebaseMetadata, name: Word) -> String {
    codebase.get_class_like(name).map_or_else(
        || name.to_string(),
        |class| class.original_name.to_string().rsplit(['\\', '.']).next().unwrap_or_default().to_owned(),
    )
}

/// A read of an object's state before an `await`: the call that read it, and where.
struct Read {
    key: String,
    text: String,
    end: u32,
    line: u32,
}

/// A local that holds an object the awaited call `call` returned from a field of its object.
struct Kept {
    /// The call as written, without its arguments: `this.users.find`.
    call: String,
    /// The method it runs, with its class: `CachedUsers.find`.
    method: String,
    /// The object's class, as `User`.
    class: String,
    /// The line of the call.
    line: u32,
    /// The field the object is kept in.
    field: String,
}

struct Safety<'ctx, 'arena> {
    names: &'ctx ResolvedNames<'arena>,
    codebase: &'ctx CodebaseMetadata,
    artifacts: &'ctx AnalysisArtifacts,
    source: &'ctx [u8],
    lines: &'ctx mago_database::file::File,
    class: &'ctx ClassLikeMetadata,
    method_name: String,
    /// The offset where the latest `await` ended, and the line it is on.
    awaited: Option<(u32, u32)>,
    reads: Vec<Read>,
    kept: HashMap<Vec<u8>, Kept>,
    changed: Vec<u32>,
    findings: Vec<Finding>,
}

impl<'ctx, 'arena> Safety<'ctx, 'arena> {
    fn text(&self, span: Span) -> String {
        String::from_utf8_lossy(
            self.source.get(span.start.offset as usize..span.end.offset as usize).unwrap_or_default(),
        )
        .into_owned()
    }

    fn line(&self, offset: u32) -> u32 {
        self.lines.line_number(offset) + 1
    }

    /// The method a call runs, as the analysis resolved it, with its class.
    fn callee(&self, call: &impl HasSpan) -> Option<(Word, &'ctx FunctionLikeMetadata)> {
        self.artifacts.get_callees(call).find_map(|target| match target {
            CallTarget::FunctionLike { callee: FunctionLikeIdentifier::Method(class, method), .. } => {
                self.codebase.get_method(*class, *method).map(|found| (*class, found))
            }
            _ => None,
        })
    }

    /// Whether every object `expression` can be is one a call changes only through its own methods.
    fn is_synchronized(&self, expression: &Expression<'_>) -> bool {
        self.artifacts.get_expression_type(expression).is_some_and(|ty| {
            let objects: Vec<Word> = ty
                .types
                .iter()
                .filter_map(|atomic| match atomic {
                    TAtomic::Object(TObject::Named(named)) => Some(named.name),
                    _ => None,
                })
                .collect();

            !objects.is_empty() && objects.iter().all(|name| is_shared_safely(self.codebase, *name))
        })
    }

    fn class_display(&self, expression: &Expression<'_>) -> String {
        self.artifacts
            .get_expression_type(expression)
            .and_then(|ty| {
                ty.types.iter().find_map(|atomic| match atomic {
                    TAtomic::Object(TObject::Named(named)) => Some(object_display(self.codebase, named.name)),
                    _ => None,
                })
            })
            .unwrap_or_else(|| "object".to_owned())
    }

    /// A change of `this.field`, or of the object it holds, written as `written` at `span`. `receiver` is the object a
    /// call changes through `via`, and `None` for an assignment to the field.
    fn change(&mut self, span: Span, field: &[u8], via: Option<&str>, receiver: Option<&Expression<'_>>) {
        let Some((_, await_line)) = self.awaited.filter(|(end, _)| *end <= span.start.offset) else {
            return;
        };
        if self.changed.contains(&span.start.offset) {
            return;
        }
        let key = format!("this.{}", String::from_utf8_lossy(field).trim_start_matches('$'));
        let awaited_end = self.awaited.map_or(0, |(end, _)| end);
        if let Some(receiver) = receiver
            && let Some(read) = self.reads.iter().find(|read| read.key == key && read.end < awaited_end)
        {
            let with = via.map_or_else(String::new, |via| format!(" with `{via}`"));
            let class = self.class_display(receiver);
            self.changed.push(span.start.offset);
            self.findings.push((
                IssueCode::AsyncSharedState,
                Issue::error(format!(
                    "`{}` checks `{}` on line {} and changes `{key}`{with} on line {}, after an `await`.",
                    self.method_name,
                    read.text,
                    read.line,
                    self.line(span.start.offset)
                ))
                .with_annotation(Annotation::primary(span).with_message("Changed here."))
                .with_help(format!(
                    "Another call can change it in between. Move the check and the change into one method of a synchronized `{class}`."
                )),
            ));

            return;
        }
        if receiver.is_none() && self.class.is_synchronized {
            return;
        }
        // A page shows what it holds again after each step, and no thread but the browser's one runs its events.
        let is_view = self.codebase.file_name(span.file_id).is_some_and(|name| is_markup_name(name.as_bytes()));
        if is_view || self.class.methods.contains(&self.class.method_key(mago_word::word(b"pageDraw"))) {
            return;
        }
        if receiver.is_some_and(|receiver| self.is_synchronized(receiver)) {
            return;
        }
        self.changed.push(span.start.offset);
        let changed = match receiver {
            Some(receiver) => self.class_of(receiver),
            None => Some(self.class),
        };
        let class = match (changed, receiver) {
            (Some(changed), _) => object_display(self.codebase, changed.name),
            (None, Some(receiver)) => self.class_display(receiver),
            (None, None) => object_display(self.codebase, self.class.name),
        };
        let mut issue = Issue::error(format!(
            "`{}` changes `{key}` after an `await` on line {await_line}, so another call can run in between.",
            self.method_name
        ))
        .with_annotation(Annotation::primary(span).with_message("Changed here."))
        .with_help(format!("Declare `{class}` synchronized."));
        if let Some(changed) = changed
            && changed.flags.is_user_defined()
            && let Some(keyword) = changed.class_keyword_span
        {
            issue =
                issue.with_file_edits(keyword.file_id, vec![TextEdit::insert(keyword.start.offset, "synchronized ")]);
        }
        self.findings.push((IssueCode::AsyncSharedState, issue));
    }

    /// The class of the object `expression` holds, when it is one class-like the codebase declares.
    fn class_of(&self, expression: &Expression<'_>) -> Option<&'ctx ClassLikeMetadata> {
        self.artifacts.get_expression_type(expression)?.types.iter().find_map(|atomic| match atomic {
            TAtomic::Object(TObject::Named(named)) => self.codebase.get_class_like(named.name),
            _ => None,
        })
    }

    /// A change, written `written` at `span`, of the object the local `name` holds, when a field keeps that object.
    fn change_kept(&mut self, span: Span, name: &[u8], written: &str, receiver: &Expression<'_>) {
        let Some(kept) = self.kept.get(name) else {
            return;
        };
        if self.changed.contains(&span.start.offset) || self.is_synchronized(receiver) {
            return;
        }
        let message = format!(
            "`{written}` changes the {class} `{call}` returned on line {line}, and `{method}` keeps it in `this.{field}`, so another call can hold the same {class}.",
            class = kept.class,
            line = kept.line,
            call = kept.call,
            method = kept.method,
            field = kept.field,
        );
        let help =
            format!("Ask `{}` for a copy, or return it `readonly`.", kept.call.rsplit('.').next().unwrap_or_default());
        self.changed.push(span.start.offset);
        self.findings.push((
            IssueCode::AsyncSharedState,
            Issue::error(message)
                .with_annotation(Annotation::primary(span).with_message("Changed here."))
                .with_help(help),
        ));
    }

    /// A write to `target`: a field of `this`, or the object a kept local holds.
    fn written(&mut self, target: &'arena Expression<'arena>, span: Span) {
        let written = self.text(target.span());
        if let Some(field) = this_field(self.names, target) {
            self.change(span, field, None, None);
        } else if let Some(name) = root_local(self.names, target) {
            self.change_kept(span, name, &written, target);
        }
    }

    /// Records that `local` holds what the awaited `value` gave, when a field of its object keeps it.
    fn note_local(&mut self, local: &'arena [u8], value: &'arena Expression<'arena>) {
        let Expression::UnaryPrefix(UnaryPrefix { operator: UnaryPrefixOperator::Await(_), operand }) =
            value.unparenthesized()
        else {
            self.kept.remove(local);
            return;
        };
        let Expression::Call(Call::Method(call)) = operand.unparenthesized() else {
            return;
        };
        let Some((class, method)) = self.callee(call) else {
            return;
        };
        let (Some(field), Some(returned)) = (method.kept_result, method.return_type_metadata.as_ref()) else {
            return;
        };
        let Some(object) = plain_objects(self.codebase, &returned.type_union).first().copied() else {
            return;
        };
        let call_text = self.text(call.object.span().join(call.method.span()));
        self.kept.insert(
            local.to_vec(),
            Kept {
                call: call_text,
                method: format!("{}.{}", object_display(self.codebase, class), method.original_name),
                class: object_display(self.codebase, object),
                line: self.line(call.span().start.offset),
                field: field.as_str().unwrap_or_default().trim_start_matches('$').to_owned(),
            },
        );
    }
}

/// Walks a method's body, which `Safety` follows.
struct SafetyWalker;

impl<'ast, 'arena> MutWalker<'ast, 'arena, Safety<'_, 'arena>> for SafetyWalker {
    fn walk_out_unary_prefix(&mut self, unary: &'ast UnaryPrefix<'arena>, safety: &mut Safety<'_, 'arena>) {
        if matches!(unary.operator, UnaryPrefixOperator::Await(_)) {
            let end = unary.span().end.offset;
            safety.awaited = Some((end, safety.line(unary.span().start.offset)));
        }
    }

    fn walk_in_unary_prefix(&mut self, unary: &'ast UnaryPrefix<'arena>, safety: &mut Safety<'_, 'arena>) {
        if unary.operator.is_increment_or_decrement() {
            safety.written(unary.operand, unary.span());
        }
    }

    fn walk_in_unary_postfix(&mut self, unary: &'ast UnaryPostfix<'arena>, safety: &mut Safety<'_, 'arena>) {
        safety.written(unary.operand, unary.span());
    }

    fn walk_in_assignment(&mut self, assignment: &'ast Assignment<'arena>, safety: &mut Safety<'_, 'arena>) {
        safety.written(assignment.lhs, assignment.span());
    }

    fn walk_out_assignment(&mut self, assignment: &'ast Assignment<'arena>, safety: &mut Safety<'_, 'arena>) {
        if let Some(name) = local_name(safety.names, assignment.lhs) {
            safety.note_local(name, assignment.rhs);
        }
    }

    fn walk_out_local_declaration(
        &mut self,
        declaration: &'ast LocalDeclaration<'arena>,
        safety: &mut Safety<'_, 'arena>,
    ) {
        if let LocalTarget::Name(name) = &declaration.target {
            safety.note_local(name.value, declaration.value);
        }
    }

    fn walk_in_method_call(&mut self, call: &'ast MethodCall<'arena>, safety: &mut Safety<'_, 'arena>) {
        check_parallel_own_calls(safety, call.object, &call.method, &call.argument_list, call.span());
        let Some((_, method)) = safety.callee(call) else {
            return;
        };
        if let Some(field) = this_field(safety.names, call.object) {
            let key = format!("this.{}", String::from_utf8_lossy(field).trim_start_matches('$'));
            if method.writes_this {
                safety.change(
                    call.span(),
                    field,
                    Some(method.original_name.as_str().unwrap_or_default()),
                    Some(call.object),
                );
            } else if !method.is_async {
                let text = safety.text(call.span());
                let end = call.span().end.offset;
                let line = safety.line(call.span().start.offset);
                safety.reads.push(Read { key, text, end, line });
            }
        } else if method.writes_this
            && !is_this(safety.names, call.object)
            && let Some(name) = root_local(safety.names, call.object)
        {
            let written = safety.text(call.span());
            safety.change_kept(call.span(), name, &written, call.object);
        }
    }

    fn walk_in_static_method_call(&mut self, call: &'ast StaticMethodCall<'arena>, safety: &mut Safety<'_, 'arena>) {
        check_parallel_own_calls(safety, call.class, &call.method, &call.argument_list, call.span());
    }
}

/// Refuses a synchronized class's method that runs calls of its own object in `Async.parallel`, written
/// `Async.parallel(…)` as a static call or as the dotted call PHP# parses it as.
fn check_parallel_own_calls<'arena>(
    safety: &mut Safety<'_, 'arena>,
    class: &Expression<'arena>,
    method: &ClassLikeMemberSelector<'arena>,
    argument_list: &ArgumentList<'arena>,
    span: Span,
) {
    if !safety.class.is_synchronized || !safety.is_parallel(class, method) {
        return;
    }
    let own: Vec<String> = argument_list
        .arguments
        .iter()
        .map(|argument| match argument {
            Argument::Positional(argument) => argument.value,
            Argument::Named(argument) => argument.value,
        })
        .filter_map(|value| match value.unparenthesized() {
            Expression::Call(Call::Method(inner)) if is_this(safety.names, inner.object) => {
                Some(safety.text(inner.span()))
            }
            _ => None,
        })
        .collect();
    if own.is_empty() {
        return;
    }
    let calls = match own.as_slice() {
        [only] => format!("`{only}` of its own synchronized class"),
        [init @ .., last] => format!(
            "{} and `{last}` of its own synchronized class",
            init.iter().map(|call| format!("`{call}`")).collect::<Vec<_>>().join(", ")
        ),
        [] => return,
    };
    safety.findings.push((
        IssueCode::AsyncSharedState,
        Issue::error(format!(
            "`{}` runs {calls} in `Async.parallel`, so they would interleave inside it.",
            safety.method_name
        ))
        .with_annotation(Annotation::primary(span).with_message("Run here."))
        .with_help("Await them one after the other, or move them to another object."),
    ));
}

impl Safety<'_, '_> {
    /// Whether `call` is `Async.parallel` or `Async.parallelAtMost`.
    fn is_parallel(&self, class: &Expression<'_>, method: &ClassLikeMemberSelector<'_>) -> bool {
        let Expression::ConstantAccess(class) = class else {
            return false;
        };
        let ClassLikeMemberSelector::Identifier(method) = method else {
            return false;
        };

        self.names.resolve(&class.name).is_some_and(|name| name.eq_ignore_ascii_case(b"Sharp\\Async"))
            && (method.value.eq_ignore_ascii_case(b"parallel") || method.value.eq_ignore_ascii_case(b"parallelAtMost"))
    }
}
