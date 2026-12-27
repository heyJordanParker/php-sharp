//! Spec section 29: a matched route's handler runs once the front controller's `main` returns, after every `Routes`
//! call, so a method that maps routes writes its chain as a statement of its own, and nothing that runs after its first
//! `Routes` call has an effect. A chain inside a `try`, a `using` or a lambda passed to another call is refused here,
//! since the handler runs outside it. The calls after the first `Routes` call go to the method's effect summary, which
//! the effect rules refuse once the solve knows each callee's effects.

use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::callable::TCallable;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::union::TUnion;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::ArrowFunction;
use mago_syntax::cst::Block;
use mago_syntax::cst::Call;
use mago_syntax::cst::Class;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Closure;
use mago_syntax::cst::DoWhile;
use mago_syntax::cst::Expression;
use mago_syntax::cst::For;
use mago_syntax::cst::ForOf;
use mago_syntax::cst::Foreach;
use mago_syntax::cst::If;
use mago_syntax::cst::Instantiation;
use mago_syntax::cst::Literal;
use mago_syntax::cst::LocalDeclaration;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodCall;
use mago_syntax::cst::Program;
use mago_syntax::cst::Property;
use mago_syntax::cst::Try;
use mago_syntax::cst::While;
use mago_syntax::walker::Walker;
use mago_word::Word;
use mago_word::word;

use crate::artifacts::AnalysisArtifacts;
use crate::code::IssueCode;
use crate::context::Context;
use crate::effects::AfterRoutes;
use crate::effects::AfterRoutesCall;
use crate::effects::Body;
use crate::utils::quoted_source;

const TRY_FIX: &str = "catch in a filter around the routes, as `.group(\"\", this.errors.handle, …)`";
const USING_FIX: &str = "dispose in the handler's own scope, which ends with the request";
const CALL_FIX: &str = "wrap the work in a filter";

/// Refuses each method whose `Routes` calls are inside a `try`, a `using` or a lambda another call takes, and records
/// the calls that run after each method's first `Routes` call in its effect summary.
pub(crate) fn check_routes_chains<'arena>(
    context: &mut Context<'_, 'arena>,
    artifacts: &mut AnalysisArtifacts,
    program: &Program<'arena>,
) {
    if context.source_file.is_standard_library {
        return;
    }
    let mut chains = Chains { context, artifacts, class: None, method: None, member: None };
    ChainWalker.walk_program(program, &mut chains);
}

/// The class a walk is in: its full name, and its short name as messages write it.
struct ClassName {
    name: Word,
    short: String,
}

/// The routes written side by side, in a method's body or in one group's `map`, the lines that open them to a protocol,
/// and what `.openapi` refuses of them when one of its lines is there.
#[derive(Default)]
struct Side {
    /// Where the name of each `.openapi` line stands.
    openapi: Vec<Span>,
    /// Where the name of each `.mcp` line stands.
    mcp: Vec<Span>,
    /// Where the name of each `.graphql` line stands.
    graphql: Vec<Span>,
    /// Where the first route or group beside them stands.
    mapped: Option<u32>,
    refused: Vec<(Span, String)>,
}

impl Side {
    /// Keeps where a route or a group stands, by its name.
    fn map_at(&mut self, name: Span) {
        let at = name.start.offset;
        self.mapped = Some(self.mapped.map_or(at, |first| first.min(at)));
    }
}

/// What the walk knows of the method it is in.
struct MethodChains {
    body: Body,
    qualified: String,
    first: Option<(Span, String)>,
    reported: bool,
    tries: usize,
    usings: Vec<bool>,
    /// Each lambda the walk is in, with the call that takes it when that call is no `Routes` call.
    lambdas: Vec<Option<String>>,
    /// The call that takes each lambda written as an argument, by the lambda's start.
    lambda_callees: Vec<(u32, Option<String>)>,
    loops: Vec<Span>,
    /// Each loop a `Routes` call is in, whose every step runs after that call.
    loops_with_routes: Vec<Span>,
    routes_calls: Vec<Span>,
    calls: Vec<(Span, String)>,
    /// Each lambda the method writes, whose body is an effect body of its own that a call given it runs.
    written_lambdas: Vec<Span>,
    ifs: usize,
    /// The start of each lambda that is a group's `map`.
    maps: Vec<u32>,
    /// The method's body, and inside it each group's `map` the walk is in.
    sides: Vec<Side>,
}

struct Chains<'walk, 'ctx, 'arena> {
    context: &'walk mut Context<'ctx, 'arena>,
    artifacts: &'walk mut AnalysisArtifacts,
    class: Option<ClassName>,
    method: Option<MethodChains>,
    /// The member of the class the walk is in, as messages name it: `Paths.beta` or `Web.main`.
    member: Option<String>,
}

impl Chains<'_, '_, '_> {
    fn is_routes(&self, node: &impl HasSpan) -> bool {
        self.is_named(node, b"Sharp\\Net\\Routes")
    }

    fn is_named(&self, node: &impl HasSpan, class: &[u8]) -> bool {
        self.artifacts.get_expression_type(node).is_some_and(|value| {
            value.types.iter().any(|atomic| {
                matches!(atomic, TAtomic::Object(TObject::Named(named)) if named.name.as_bytes().eq_ignore_ascii_case(class))
            })
        })
    }

    /// Refuses a `RoutePath` built from anything but one string literal, since each route check reads its pattern.
    fn route_path(&mut self, instantiation: &Instantiation<'_>) {
        if !self.is_named(instantiation, b"Sharp\\Net\\RoutePath") {
            return;
        }
        let Some(pattern) = instantiation
            .argument_list
            .as_ref()
            .and_then(|arguments| arguments.arguments.first())
            .map(|argument| argument.value())
        else {
            return;
        };
        if matches!(pattern, Expression::Literal(Literal::String(_))) {
            return;
        }
        let member = self.member.clone().unwrap_or_default();
        let message = format!(
            "`{member}` builds its `RoutePath` from `{}`. Write the pattern as one string literal, so the compiler can check every route against it.",
            quoted_source(self.context, pattern.span())
        );
        self.context.collector.report_with_code(
            IssueCode::InvalidArgument,
            Issue::error(message).with_annotation(Annotation::primary(pattern.span()).with_message("Built here.")),
        );
    }

    /// The call as written up to its arguments, as `this.audit.log`.
    fn callee(&self, call: Span, arguments: Span) -> String {
        quoted_source(self.context, Span::new(call.file_id, call.start, arguments.start))
    }

    /// Takes a `Routes` call: it is refused inside a `try`, a `using` or a lambda another call takes, and the calls
    /// after the first one run after it.
    fn routes_call(&mut self, span: Span, written: impl FnOnce(&Self) -> String) {
        let Some(method) = self.method.as_ref() else {
            return;
        };
        let wrapped = if method.tries > 0 {
            Some(("a `try`".to_owned(), TRY_FIX))
        } else if method.usings.iter().any(|using| *using) {
            Some(("a `using`".to_owned(), USING_FIX))
        } else {
            method
                .lambdas
                .iter()
                .rev()
                .find_map(Option::as_ref)
                .map(|callee| (format!("a lambda passed to `{callee}`"), CALL_FIX))
        };
        let first = method.first.is_none().then(|| written(self));
        let Some(method) = self.method.as_mut() else {
            return;
        };
        method.routes_calls.push(span);
        method.loops_with_routes.extend(method.loops.iter().copied());
        if let Some(first) = first {
            method.first = Some((span, first));
        }
        if let Some((inside, fix)) = wrapped
            && !method.reported
        {
            method.reported = true;
            let message = format!(
                "`{}` maps its routes inside {inside}. The matched route's handler runs once `main` returns, outside it: {fix}.",
                method.qualified
            );
            self.context.collector.report_with_code(
                IssueCode::InvalidArgument,
                Issue::error(message).with_annotation(Annotation::primary(span).with_message("Mapped here.")),
            );
        }
    }

    /// Keeps what `.openapi` beside this `Routes` call would refuse of it: a route in a loop or an `if`, and a handler
    /// that gives a bare `HttpResponse`.
    fn side_call(&mut self, call: &MethodCall<'_>) {
        let ClassLikeMemberSelector::Identifier(name) = &call.method else {
            return;
        };
        let arguments: Vec<&Expression<'_>> =
            call.argument_list.arguments.iter().map(|argument| argument.value()).collect();
        let (path_at, handler_at) = match name.value {
            b"openapi" => {
                if let Some(side) = self.method.as_mut().and_then(|method| method.sides.last_mut()) {
                    side.openapi.push(name.span);
                }

                return;
            }
            b"group" => {
                if let (Some(map), Some(method)) = (arguments.get(2), self.method.as_mut()) {
                    method.maps.push(map.span().start.offset);
                    if let Some(side) = method.sides.last_mut() {
                        side.map_at(name.span);
                    }
                }

                return;
            }
            b"mcp" => {
                if let Some(side) = self.method.as_mut().and_then(|method| method.sides.last_mut()) {
                    side.mcp.push(name.span);
                }

                return;
            }
            b"graphql" => {
                if let Some(side) = self.method.as_mut().and_then(|method| method.sides.last_mut()) {
                    side.graphql.push(name.span);
                }

                return;
            }
            b"get" | b"post" | b"put" | b"patch" | b"delete" => (0, 1),
            b"map" => (1, 2),
            b"tool" => {
                if let Some(side) = self.method.as_mut().and_then(|method| method.sides.last_mut()) {
                    side.map_at(name.span);
                }

                return;
            }
            _ => return,
        };
        let (Some(path), Some(handler)) = (arguments.get(path_at), arguments.get(handler_at)) else {
            return;
        };
        let pattern = self.pattern(path);
        let bare = self.artifacts.get_expression_type(*handler).is_some_and(|given| {
            given.types.iter().any(|atomic| {
                matches!(atomic, TAtomic::Callable(TCallable::Signature(signature))
                    if signature.get_return_type().is_some_and(gives_response))
            })
        });
        let Some(method) = self.method.as_mut() else {
            return;
        };
        let guard = match (method.loops.is_empty(), method.ifs) {
            (false, _) => Some(("a loop", "loop")),
            (true, 0) => None,
            (true, _) => Some(("an `if`", "`if`")),
        };
        let qualified = &method.qualified;
        let Some(side) = method.sides.last_mut() else {
            return;
        };
        side.map_at(name.span);
        if let Some((inside, outside)) = guard {
            side.refused.push((
                path.span(),
                format!(
                    "`{qualified}` maps `{pattern}` in {inside} beside `.openapi`, and its address isn't known when the build runs. Write it outside the {outside}, or in a group with no `.openapi`."
                ),
            ));
        }
        if bare {
            side.refused.push((
                handler.span(),
                format!(
                    "The handler of `{pattern}` gives a bare `HttpResponse`, which `.openapi` can't describe. Give `Created<T>` or `FileContent`, or move a redirect to a group of its own."
                ),
            ));
        }
    }

    /// A route's pattern where its `RoutePath` is written at the route, and else the value as written.
    fn pattern(&self, path: &Expression<'_>) -> String {
        if let Expression::Instantiation(instantiation) = path
            && let Some(Expression::Literal(Literal::String(pattern))) = instantiation
                .argument_list
                .as_ref()
                .and_then(|arguments| arguments.arguments.first())
                .map(|argument| argument.value())
            && let Some(pattern) = pattern.value
        {
            return String::from_utf8_lossy(pattern).into_owned();
        }

        quoted_source(self.context, path.span()).trim_matches('`').to_owned()
    }

    fn report_side(&mut self, qualified: &str, side: Side) {
        let mut refused = if side.openapi.is_empty() { Vec::new() } else { side.refused };
        let lines = side.openapi.into_iter().map(|span| (span, "openapi"));
        let served = side.mcp.into_iter().map(|span| (span, "mcp"));
        let queried = side.graphql.into_iter().map(|span| (span, "graphql"));
        for (span, line) in lines.chain(served).chain(queried) {
            if side.mapped.is_some_and(|first| first < span.start.offset) {
                refused
                    .push((span, format!("`{qualified}` writes `.{line}` below a route or a group. Write it first.")));
            }
        }
        refused.sort_by_key(|(span, _)| span.start.offset);
        for (span, message) in refused {
            self.context.collector.report_with_code(
                IssueCode::InvalidArgument,
                Issue::error(message).with_annotation(Annotation::primary(span).with_message("Mapped here.")),
            );
        }
    }

    /// Writes the calls that run after the method's first `Routes` call into its effect summary.
    fn finish(&mut self, method: MethodChains) {
        let Some((first, routes_call)) = method.first else {
            return;
        };
        let after = |span: Span| {
            (span.start.offset >= first.end.offset
                || method.loops_with_routes.iter().any(|looped| looped.has_offset(span.start.offset)))
                && !method.routes_calls.iter().any(|routes| routes.has_offset(span.start.offset))
        };
        let line = self.context.source_file.line_number(first.start.offset) + 1;
        let lambdas: Vec<(Span, Body)> = method
            .written_lambdas
            .iter()
            .filter_map(|span| match FunctionLikeIdentifier::for_closure(self.context.source_file, *span) {
                FunctionLikeIdentifier::Closure(name) => Some((*span, Body::Lambda(name))),
                _ => None,
            })
            .collect();
        let Some(summary) =
            self.artifacts.effect_summaries.iter_mut().rev().find(|summary| summary.body == method.body)
        else {
            return;
        };
        let inside = |span: Span, call: Span| call.has_offset(span.start.offset) && call.has_offset(span.end.offset);
        let mut calls: Vec<AfterRoutesCall> = method
            .calls
            .into_iter()
            .filter(|(span, _)| after(*span))
            .map(|(span, written)| AfterRoutesCall {
                span,
                written,
                has_effect: summary.effects.iter().any(|(_, effect, _)| inside(*effect, span)),
                callees: summary
                    .calls
                    .iter()
                    .filter(|call| inside(call.span, span))
                    .map(|call| call.callee)
                    .chain(lambdas.iter().filter(|(lambda, _)| inside(*lambda, span)).map(|(_, body)| *body))
                    .collect(),
            })
            .collect();
        if calls.is_empty() {
            return;
        }
        calls.sort_by_key(|call| call.span.start.offset);
        summary.after_routes = Some(AfterRoutes { method: method.qualified, routes_call, line, calls });
    }
}

/// Whether a handler of this return type gives an `HttpResponse`, awaited or in a `Result` or not.
fn gives_response(given: &TUnion) -> bool {
    given.types.iter().any(|atomic| {
        let TAtomic::Object(TObject::Named(named)) = atomic else {
            return false;
        };
        let name = named.name.as_bytes();

        name.eq_ignore_ascii_case(b"Sharp\\Net\\HttpResponse")
            || ((name.eq_ignore_ascii_case(b"Sharp\\Async") || name.eq_ignore_ascii_case(b"Sharp\\Result"))
                && named.type_parameters.as_ref().and_then(|parameters| parameters.first()).is_some_and(gives_response))
    })
}

fn method_body(codebase: &CodebaseMetadata, class: Word, method: &[u8]) -> Option<Body> {
    let metadata = codebase.get_class_like(class)?;

    Some(Body::Method(metadata.name, metadata.method_key(word(method))))
}

struct ChainWalker;

impl<'ast, 'arena> Walker<'ast, 'arena, Chains<'_, '_, 'arena>> for ChainWalker {
    fn walk_in_class(&self, class: &'ast Class<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        let name = chains.context.resolved_names.get(&class.name);
        chains.class =
            Some(ClassName { name: word(name), short: String::from_utf8_lossy(class.name.value).into_owned() });
    }

    fn walk_out_class(&self, _class: &'ast Class<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        chains.class = None;
    }

    fn walk_in_method(&self, method: &'ast Method<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        let Some(class) = chains.class.as_ref() else {
            return;
        };
        let Some(body) = method_body(chains.context.codebase, class.name, method.name.value) else {
            return;
        };
        let qualified = format!("{}.{}", class.short, String::from_utf8_lossy(method.name.value));
        chains.member = Some(qualified.clone());
        chains.method = Some(MethodChains {
            body,
            qualified,
            first: None,
            reported: false,
            tries: 0,
            usings: Vec::new(),
            lambdas: Vec::new(),
            lambda_callees: Vec::new(),
            loops: Vec::new(),
            loops_with_routes: Vec::new(),
            routes_calls: Vec::new(),
            calls: Vec::new(),
            written_lambdas: Vec::new(),
            ifs: 0,
            maps: Vec::new(),
            sides: vec![Side::default()],
        });
    }

    fn walk_in_property(&self, property: &'ast Property<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        if let Some(class) = chains.class.as_ref() {
            let name = String::from_utf8_lossy(property.first_variable().name);
            chains.member = Some(format!("{}.{}", class.short, name.trim_start_matches('$')));
        }
    }

    fn walk_out_property(&self, _property: &'ast Property<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        chains.member = None;
    }

    fn walk_out_method(&self, _method: &'ast Method<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        chains.member = None;
        if let Some(mut method) = chains.method.take() {
            if let Some(side) = method.sides.pop() {
                chains.report_side(&method.qualified, side);
            }
            chains.finish(method);
        }
    }

    fn walk_in_block(&self, _block: &'ast Block<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        if let Some(method) = chains.method.as_mut() {
            method.usings.push(false);
        }
    }

    fn walk_out_block(&self, _block: &'ast Block<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        if let Some(method) = chains.method.as_mut() {
            method.usings.pop();
        }
    }

    fn walk_in_local_declaration(
        &self,
        declaration: &'ast LocalDeclaration<'arena>,
        chains: &mut Chains<'_, '_, 'arena>,
    ) {
        if declaration.is_using()
            && let Some(method) = chains.method.as_mut()
            && let Some(using) = method.usings.last_mut()
        {
            *using = true;
        }
    }

    fn walk_in_try(&self, _try: &'ast Try<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        if let Some(method) = chains.method.as_mut() {
            method.tries += 1;
        }
    }

    fn walk_out_try(&self, _try: &'ast Try<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        if let Some(method) = chains.method.as_mut() {
            method.tries -= 1;
        }
    }

    fn walk_in_foreach(&self, node: &'ast Foreach<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        enter_loop(chains, node.span());
    }

    fn walk_out_foreach(&self, _node: &'ast Foreach<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        leave_loop(chains);
    }

    fn walk_in_for(&self, node: &'ast For<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        enter_loop(chains, node.span());
    }

    fn walk_out_for(&self, _node: &'ast For<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        leave_loop(chains);
    }

    fn walk_in_for_of(&self, node: &'ast ForOf<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        enter_loop(chains, node.span());
    }

    fn walk_out_for_of(&self, _node: &'ast ForOf<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        leave_loop(chains);
    }

    fn walk_in_while(&self, node: &'ast While<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        enter_loop(chains, node.span());
    }

    fn walk_out_while(&self, _node: &'ast While<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        leave_loop(chains);
    }

    fn walk_in_do_while(&self, node: &'ast DoWhile<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        enter_loop(chains, node.span());
    }

    fn walk_out_do_while(&self, _node: &'ast DoWhile<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        leave_loop(chains);
    }

    fn walk_in_if(&self, _node: &'ast If<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        if let Some(method) = chains.method.as_mut() {
            method.ifs += 1;
        }
    }

    fn walk_out_if(&self, _node: &'ast If<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        if let Some(method) = chains.method.as_mut() {
            method.ifs -= 1;
        }
    }

    fn walk_in_closure(&self, closure: &'ast Closure<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        enter_lambda(chains, closure.span());
    }

    fn walk_out_closure(&self, closure: &'ast Closure<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        leave_lambda(chains, closure.span());
    }

    fn walk_in_arrow_function(&self, arrow: &'ast ArrowFunction<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        enter_lambda(chains, arrow.span());
    }

    fn walk_out_arrow_function(&self, arrow: &'ast ArrowFunction<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        leave_lambda(chains, arrow.span());
    }

    fn walk_in_instantiation(&self, instantiation: &'ast Instantiation<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        chains.route_path(instantiation);
        if chains.method.is_none() {
            return;
        }
        let span = instantiation.span();
        if chains.is_routes(instantiation) {
            chains.routes_call(span, |chains| quoted_source(chains.context, span));

            return;
        }
        let written = match &instantiation.argument_list {
            Some(arguments) => format!("{}(…)", chains.callee(span, arguments.span())),
            None => quoted_source(chains.context, span),
        };
        if let Some(method) = chains.method.as_mut() {
            method.calls.push((span, written));
        }
    }

    fn walk_in_call(&self, call: &'ast Call<'arena>, chains: &mut Chains<'_, '_, 'arena>) {
        if chains.method.is_none() {
            return;
        }
        let span = call.span();
        let arguments = call.get_argument_list();
        let values: Vec<&Expression<'arena>> = arguments.arguments.iter().map(|argument| argument.value()).collect();
        let maps = chains.is_routes(call)
            || values.iter().any(|value| chains.is_routes(*value))
            || matches!(call, Call::Method(method_call) if chains.is_routes(method_call.object));
        let callee = chains.callee(span, arguments.span());
        let lambda_callee = (!maps).then(|| callee.clone());
        if let Some(method) = chains.method.as_mut() {
            for value in &values {
                if matches!(value, Expression::Closure(_) | Expression::ArrowFunction(_)) {
                    method.lambda_callees.push((value.span().start.offset, lambda_callee.clone()));
                }
            }
        }
        if let Call::Method(method_call) = call
            && chains.is_routes(method_call.object)
        {
            chains.side_call(method_call);
        }
        if maps {
            chains.routes_call(span, |chains| {
                let first =
                    values.first().map_or_else(String::new, |value| quoted_source(chains.context, value.span()));
                let rest = if values.len() > 1 { ", …" } else { "" };

                format!("{callee}({first}{rest})")
            });
        } else if let Some(method) = chains.method.as_mut() {
            method.calls.push((span, format!("{callee}(…)")));
        }
    }
}

fn enter_loop(chains: &mut Chains<'_, '_, '_>, span: Span) {
    if let Some(method) = chains.method.as_mut() {
        method.loops.push(span);
    }
}

fn leave_loop(chains: &mut Chains<'_, '_, '_>) {
    if let Some(method) = chains.method.as_mut() {
        method.loops.pop();
    }
}

fn enter_lambda(chains: &mut Chains<'_, '_, '_>, span: Span) {
    if let Some(method) = chains.method.as_mut() {
        let callee = method
            .lambda_callees
            .iter()
            .find(|(start, _)| *start == span.start.offset)
            .and_then(|(_, callee)| callee.clone());
        method.lambdas.push(callee);
        method.written_lambdas.push(span);
        if method.maps.contains(&span.start.offset) {
            method.sides.push(Side::default());
        }
    }
}

fn leave_lambda(chains: &mut Chains<'_, '_, '_>, span: Span) {
    let Some(method) = chains.method.as_mut() else {
        return;
    };
    method.lambdas.pop();
    if method.maps.contains(&span.start.offset)
        && let Some(side) = method.sides.pop()
    {
        let qualified = method.qualified.clone();
        chains.report_side(&qualified, side);
    }
}
