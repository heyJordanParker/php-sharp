//! Spec section 29: a route's handler, a route group's filter and a command's handler run after the call that maps them,
//! through the dispatch `mago compile` writes for that call site, so each is written at its call, as a method reference
//! or a lambda, and holds nothing that is gone once the method that maps it returns.

use std::borrow::Cow;

use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::callable::TCallable;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::comparator::ComparisonResult;
use mago_codex::ttype::comparator::union_comparator;
use mago_codex::ttype::expander::get_signature_of_function_like_identifier;
use mago_codex::ttype::union::TUnion;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;

use mago_word::word;

use crate::artifacts::AnalysisArtifacts;
use crate::code::IssueCode;
use crate::context::Context;
use crate::context::block::BlockContext;
use crate::context::block::BreakContext;
use crate::invocation::Invocation;
use crate::invocation::InvocationTarget;
use crate::utils::expression::get_direct_variable_id;
use crate::utils::names::display_sharp_type;

/// What a call maps, for the errors that name it.
enum Mapped {
    /// A route's handler, named by its path's text.
    Route(String),
    /// A group's filter, named by its prefix.
    Group(String),
    /// A command's handler, named by its command.
    Command(String),
}

impl Mapped {
    fn subject(&self) -> String {
        match self {
            Mapped::Route(path) => format!("The handler of `{path}`"),
            Mapped::Group(prefix) => format!("The filter of the group `{prefix}`"),
            Mapped::Command(name) => format!("The handler of `{name}`"),
        }
    }

    fn returned_subject(&self) -> String {
        match self {
            Mapped::Route(path) => format!("The handler of `{path}`"),
            Mapped::Group(prefix) => format!("The filter of `{prefix}`"),
            Mapped::Command(name) => format!("The handler of `{name}`"),
        }
    }

    fn reader(&self) -> &'static str {
        match self {
            Mapped::Group(_) => "filter",
            Mapped::Route(_) | Mapped::Command(_) => "handler",
        }
    }

    fn example(&self) -> &'static str {
        match self {
            Mapped::Group(_) => "this.account.signedIn",
            Mapped::Route(_) => "this.orders.show",
            Mapped::Command(_) => "this.jobs.work",
        }
    }
}

/// The method a call is written in, as the errors name it: its own name, and its class's name before it.
struct Mapper {
    name: String,
    qualified: String,
    parameters: Vec<Vec<u8>>,
}

/// Refuses a handler or filter that the dispatch can't call after the method that maps it returns: a lambda that
/// captures one of that method's locals, a function a method returns, and one the method took as a parameter.
pub(crate) fn check_route_handlers(
    context: &mut Context<'_, '_>,
    block_context: &BlockContext<'_>,
    invocation: &Invocation<'_, '_, '_>,
) {
    let Some(FunctionLikeIdentifier::Method(class, method)) = invocation.target.get_function_like_identifier() else {
        return;
    };
    let method = method.as_bytes().to_ascii_lowercase();
    let (mapped_at, handler_at) = if class.as_bytes().eq_ignore_ascii_case(b"Sharp\\Net\\Routes") {
        match method.as_slice() {
            b"get" | b"post" | b"put" | b"patch" | b"delete" | b"group" => (Some(0), 1),
            b"map" => (Some(1), 2),
            b"fallback" => (None, 0),
            _ => return,
        }
    } else if class.as_bytes().eq_ignore_ascii_case(b"Sharp\\System\\Commands") && method == b"add" {
        (Some(0), 2)
    } else {
        return;
    };
    let Some(handler) = invocation.arguments_source.get_argument(handler_at).and_then(|argument| argument.value())
    else {
        return;
    };
    let name = mapped_at
        .and_then(|index| invocation.arguments_source.get_argument(index))
        .and_then(|argument| argument.value())
        .map_or_else(|| "fallback".to_owned(), |value| written(context, value));
    let subject = match method.as_slice() {
        b"group" => Mapped::Group(name),
        b"add" => Mapped::Command(name),
        _ => Mapped::Route(name),
    };
    let mapper = mapping_method(context, block_context, invocation.span);

    if let Some(variable) = get_direct_variable_id(handler, context.resolved_names) {
        let variable = variable.as_bytes();
        let local = String::from_utf8_lossy(variable).trim_start_matches('$').to_owned();
        if local == "this" {
            return;
        }
        if !mapper.parameters.iter().any(|parameter| parameter.as_slice() == variable) {
            report_capture(context, &subject, &mapper, &local, handler.span());

            return;
        }
        let (verb, fix) = match subject {
            Mapped::Group(_) => ("groups its routes under", "Group them where the filter is written."),
            Mapped::Route(_) => ("maps", "Map the route where the handler is written."),
            Mapped::Command(_) => ("adds", "Add the command where the handler is written."),
        };
        context.collector.report_with_code(
            IssueCode::InvalidArgument,
            Issue::error(format!(
                "`{}` {verb} its parameter `{local}`, which the compiler can't call after `main`. {fix}",
                mapper.qualified
            ))
            .with_annotation(Annotation::primary(handler.span()).with_message("Passed here.")),
        );

        return;
    }

    match handler {
        Expression::Closure(_) | Expression::ArrowFunction(_) => {
            let captured = context
                .resolved_names
                .captures(&handler.span())
                .iter()
                .map(|(local, declared)| {
                    (String::from_utf8_lossy(local).trim_start_matches('$').to_owned(), declared.declaration)
                })
                .find(|(local, _)| local != "this");
            if let Some((local, declaration)) = captured {
                let in_loop = matches!(subject, Mapped::Route(_))
                    && block_context.break_types.iter().any(
                        |kind| matches!(kind, BreakContext::Loop(span, _) if span.has_offset(declaration.start.offset)),
                    );
                if in_loop {
                    context.collector.report_with_code(
                        IssueCode::InvalidArgument,
                        Issue::error(format!(
                            "{} captures the loop's local `{local}`, which is gone once `{}` returns. Pass it in the route's `defaults`, which the handler reads from its route.",
                            subject.subject(),
                            mapper.name,
                        ))
                        .with_annotation(Annotation::primary(handler.span()).with_message("Captured here.")),
                    );
                } else {
                    report_capture(context, &subject, &mapper, &local, handler.span());
                }
            }
        }
        Expression::Access(access) if is_method_reference(context, access) => {}
        _ => {
            context.collector.report_with_code(
                IssueCode::InvalidArgument,
                Issue::error(format!(
                    "{} is the value `{}` returns, which the compiler can't call after `main`. Name the method, as `{}`.",
                    subject.returned_subject(),
                    written(context, handler),
                    subject.example()
                ))
                .with_annotation(Annotation::primary(handler.span()).with_message("Passed here.")),
            );
        }
    }
}

/// Spec section 29: a route's handler takes only its route, so one written for `(HttpContext, TRoute)` is refused with
/// the parameter to write, in place of the two types' mismatch.
pub(crate) fn refuses_context_handler(
    context: &mut Context<'_, '_>,
    handler_type: &TUnion,
    handler: &Expression<'_>,
    target: &InvocationTarget<'_>,
) -> bool {
    let Some(FunctionLikeIdentifier::Method(class, method)) = target.get_function_like_identifier() else {
        return false;
    };
    if !class.as_bytes().eq_ignore_ascii_case(b"Sharp\\Net\\Routes")
        || !matches!(method.as_bytes().to_ascii_lowercase().as_slice(), b"get" | b"post" | b"put" | b"patch" | b"delete" | b"map")
    {
        return false;
    }
    let codebase = context.codebase;
    let route = handler_type.types.iter().find_map(|atomic| {
        let signature = match atomic {
            TAtomic::Callable(TCallable::Signature(signature)) => Cow::Borrowed(signature),
            TAtomic::Callable(TCallable::Alias(identifier)) => {
                Cow::Owned(get_signature_of_function_like_identifier(identifier, codebase)?)
            }
            _ => return None,
        };
        let [first, route] = signature.get_parameters() else {
            return None;
        };
        let takes_context = first.get_type_signature()?.types.iter().any(|parameter| {
            matches!(parameter, TAtomic::Object(TObject::Named(class))
                if class.name.as_bytes().eq_ignore_ascii_case(b"Sharp\\Net\\HttpContext"))
        });

        takes_context.then(|| route.get_type_signature().cloned())
    });
    let Some(route) = route else {
        return false;
    };
    let route = route.map_or_else(|| "TRoute".to_owned(), |route| display_sharp_type(context, &route));
    context.collector.report_with_code(
        IssueCode::InvalidArgument,
        Issue::error("A route's handler takes only its route, and this one also takes `HttpContext`.")
            .with_annotation(Annotation::primary(handler.span()).with_message("Passed here."))
            .with_help(format!(
                "Write it with the one parameter `{route}`, and take `HttpContext` in the constructor of a `scoped` class."
            )),
    );

    true
}

fn report_capture(context: &mut Context<'_, '_>, subject: &Mapped, mapper: &Mapper, local: &str, span: Span) {
    let from = match subject {
        Mapped::Route(_) => "from a service",
        Mapped::Group(_) | Mapped::Command(_) => "from `context`, or from a service",
    };
    context.collector.report_with_code(
        IssueCode::InvalidArgument,
        Issue::error(format!(
            "{} captures `{}`'s local `{local}`, which is gone once `{}` returns. Read it in the {} {from}.",
            subject.subject(),
            mapper.name,
            mapper.name,
            subject.reader()
        ))
        .with_annotation(Annotation::primary(span).with_message("Captured here.")),
    );
}

fn mapping_method(context: &Context<'_, '_>, block_context: &BlockContext<'_>, call: Span) -> Mapper {
    let class = block_context.scope.get_class_like();
    let written_in =
        block_context.scope.get_function_like().filter(|function| function.get_kind().is_method()).or_else(|| {
            let class = class?;
            class.methods.iter().filter_map(|method| context.codebase.get_method(class.name, *method)).find(|method| {
                method.span.start.offset <= call.start.offset && call.end.offset <= method.span.end.offset
            })
        });
    let name = written_in.map_or_else(|| "main".to_owned(), |method| method.original_name.to_string());
    let qualified = match class {
        Some(class) => {
            let class = class.original_name.to_string();
            format!("{}.{name}", class.rsplit('\\').next().unwrap_or(&class))
        }
        None => name.clone(),
    };

    let parameters = written_in
        .map(|method| method.parameters.iter().map(|parameter| parameter.get_name().0.as_bytes().to_vec()).collect())
        .unwrap_or_default();

    Mapper { name, qualified, parameters }
}

/// A method reference: a member of `this`, of a member chain of `this`, or of a class.
fn is_method_reference(context: &Context<'_, '_>, access: &Access<'_>) -> bool {
    match access {
        Access::Property(property) => is_receiver(context, property.object),
        Access::NullSafeProperty(property) => is_receiver(context, property.object),
        Access::ClassConstant(_) | Access::StaticProperty(_) => true,
    }
}

fn is_receiver(context: &Context<'_, '_>, expression: &Expression<'_>) -> bool {
    match expression {
        Expression::Access(access) => is_method_reference(context, access),
        Expression::Self_(_) | Expression::Static(_) | Expression::Parent(_) | Expression::Identifier(_) => true,
        Expression::ConstantAccess(_) | Expression::Variable(_) => {
            get_direct_variable_id(expression, context.resolved_names)
                .is_none_or(|variable| variable.as_bytes() == b"$this")
        }
        _ => false,
    }
}

/// The text a value is written as, with a string literal's quotes taken off.
fn written(context: &Context<'_, '_>, value: &Expression<'_>) -> String {
    if let Expression::Literal(Literal::String(string)) = value
        && let Some(text) = string.value
    {
        return String::from_utf8_lossy(text).into_owned();
    }
    let span = value.span();
    let contents = context.source_file.sharp_source();

    String::from_utf8_lossy(contents.get(span.start.offset as usize..span.end.offset as usize).unwrap_or_default())
        .into_owned()
}

/// Refuses a route's `defaults` that its struct can't take: each key is a literal that names a field of the struct its
/// path reads, and each value has that field's type.
pub(crate) fn check_route_defaults(
    context: &mut Context<'_, '_>,
    artifacts: &AnalysisArtifacts,
    invocation: &Invocation<'_, '_, '_>,
) {
    let Some(FunctionLikeIdentifier::Method(class, method)) = invocation.target.get_function_like_identifier() else {
        return;
    };
    if !class.as_bytes().eq_ignore_ascii_case(b"Sharp\\Net\\Routes") {
        return;
    }
    let (path_at, defaults_at) = match method.as_bytes().to_ascii_lowercase().as_slice() {
        b"get" | b"post" | b"put" | b"patch" | b"delete" => (0, 2),
        b"map" => (1, 3),
        _ => return,
    };
    let arguments = invocation.arguments_source.get_arguments();
    let defaults = arguments
        .iter()
        .find(|argument| argument.get_named_argument().is_some_and(|named| named.name.value == b"defaults"))
        .or_else(|| arguments.get(defaults_at).filter(|argument| argument.is_positional()))
        .and_then(|argument| argument.value());
    let Some(Expression::Array(defaults)) = defaults else {
        return;
    };
    let Some(path) = arguments.get(path_at).and_then(|argument| argument.value()) else {
        return;
    };
    let route = artifacts.get_expression_type(path).and_then(|path| {
        path.types.iter().find_map(|atomic| match atomic {
            TAtomic::Object(TObject::Named(named)) => {
                named.type_parameters.as_ref()?.first()?.types.iter().find_map(|argument| match argument {
                    TAtomic::Object(TObject::Named(route)) => Some(route.name),
                    _ => None,
                })
            }
            _ => None,
        })
    });
    let Some(route) = route else {
        return;
    };
    let codebase = context.codebase;
    let route_name = codebase.get_class_like(route).map_or_else(
        || String::from_utf8_lossy(route.as_bytes()).into_owned(),
        |metadata| {
            let name = metadata.original_name.to_string();
            name.rsplit('\\').next().unwrap_or(&name).to_owned()
        },
    );
    let fields = codebase.struct_parse_fields(route);
    let pattern = route_pattern(context, path);
    for element in defaults.elements.iter() {
        let ArrayElement::KeyValue(element) = element else {
            continue;
        };
        let key = match element.key {
            Expression::Literal(Literal::String(key)) => {
                String::from_utf8_lossy(key.value.unwrap_or_default()).into_owned()
            }
            key => {
                let kind = if get_direct_variable_id(key, context.resolved_names).is_some() {
                    "a variable"
                } else {
                    "no literal"
                };
                context.collector.report_with_code(
                    IssueCode::InvalidArgument,
                    Issue::error(format!(
                        "A `defaults` key is a literal field name, and `{}` is {kind}.",
                        written(context, key)
                    ))
                    .with_annotation(Annotation::primary(key.span()).with_message("Written here.")),
                );
                continue;
            }
        };
        if let Some(pattern) = &pattern
            && template_names(pattern).iter().any(|name| *name == key)
        {
            context.collector.report_with_code(
                IssueCode::InvalidArgument,
                Issue::error(format!(
                    "`defaults` names `{key}`, which the pattern `{pattern}` also gives: give it from one of them."
                ))
                .with_annotation(Annotation::primary(element.key.span()).with_message("Named here.")),
            );
            continue;
        }
        let Some(field) = fields.iter().find(|field| field.key == key.as_bytes()) else {
            let names: Vec<String> =
                fields.iter().map(|field| format!("`{}`", String::from_utf8_lossy(field.key))).collect();
            context.collector.report_with_code(
                IssueCode::InvalidArgument,
                Issue::error(format!(
                    "`defaults` names `{key}`, and `{route_name}` has no such field: its fields are {}.",
                    names.join(", ")
                ))
                .with_annotation(Annotation::primary(element.key.span()).with_message("Named here.")),
            );
            continue;
        };
        let Some(value) = artifacts.get_expression_type(element.value) else {
            continue;
        };
        let mut comparison = ComparisonResult::for_dialect(context.dialect);
        if !union_comparator::is_contained_by(codebase, value, field.r#type, false, false, false, &mut comparison) {
            context.collector.report_with_code(
                IssueCode::InvalidArgument,
                Issue::error(format!(
                    "`defaults` gives `{key}` {}, and `{route_name}.{key}` is {}.",
                    with_article(&display_sharp_type(context, &{
                        let mut widened = value.clone();
                        widened.widen_literals();
                        widened
                    })),
                    with_article(&display_sharp_type(context, field.r#type))
                ))
                .with_annotation(Annotation::primary(element.value.span()).with_message("Given here.")),
            );
        }
    }
}

/// A type as a message names one: "an `int`", "a `string`".
fn with_article(written: &str) -> String {
    let article = if written.starts_with(['a', 'e', 'i', 'o', 'u', 'A', 'E', 'I', 'O', 'U']) { "an" } else { "a" };

    format!("{article} `{written}`")
}

/// The pattern of the `RoutePath` a static of a class gives, as `Paths.about`, from its `new RoutePath<T>("<pattern>")`.
fn route_pattern(context: &Context<'_, '_>, path: &Expression<'_>) -> Option<String> {
    let Expression::Access(Access::Property(access)) = path else {
        return None;
    };
    let (Expression::ConstantAccess(class), ClassLikeMemberSelector::Identifier(name)) =
        (access.object, &access.property)
    else {
        return None;
    };
    let class = word(context.resolved_names.get(&class.name));
    let mut property = b"$".to_vec();
    property.extend_from_slice(name.value);
    let pattern = context.codebase.get_property(class, word(&property))?.route_pattern?;

    Some(String::from_utf8_lossy(pattern.as_bytes()).into_owned())
}

/// The name of each `{name}` segment of a route's pattern, as `RoutePath` reads `{page?}`, `{**path}` and
/// `{slug:regex(...)}`.
fn template_names(pattern: &str) -> Vec<&str> {
    pattern
        .split('/')
        .filter_map(|segment| segment.strip_prefix('{')?.split_once('}').map(|(head, _)| head))
        .map(|head| {
            let head = head.split(':').next().unwrap_or(head);
            let head = head.strip_prefix("**").unwrap_or(head);

            head.strip_suffix('?').unwrap_or(head)
        })
        .collect()
}
