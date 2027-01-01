//! What the class a view lowers to says of the values the view prints, for the class the browser runs.

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::callable::TCallable;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::union::TUnion;
use mago_database::markup::Facts;
use mago_database::markup::Form;
use mago_database::markup::Handler;
use mago_database::markup::Printed;
use mago_sharp_bridge::CheckedProgram;
use mago_span::HasSpan;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Node;
use mago_word::Word;
use mago_word::word;

use super::Concrete;
use super::Front;
use crate::mir::Type;

/// The facts of the view `checked` was lowered from.
#[must_use]
pub fn view_facts(checked: &CheckedProgram<'_>, codebase: &CodebaseMetadata) -> Facts {
    let front = Front::reading(checked, codebase);
    let mut facts = Facts::default();
    let calls = Node::Program(checked.program()).filter_map(|node| match node {
        Node::MethodCall(call) => {
            let ClassLikeMemberSelector::Identifier(name) = &call.method else {
                return None;
            };
            let Some(Argument::Positional(value)) = call.argument_list.arguments.last() else {
                return None;
            };

            Some((name.value, value.value))
        }
        _ => None,
    });
    for (name, value) in calls {
        let held = checked.types().expression_type(value);
        let found = front.concrete(held, &[]);
        let place = checked.file().contents_offset(value.span().start.offset, false) as usize;
        match name {
            b"on" | b"onAny" | b"onMouse" | b"onKey" | b"onSubmit" | b"attach" => {
                if let Some(Concrete::Function(gives, takes, _)) = found {
                    let class = takes.first().and_then(|_| taken(checked.types().expression_type(value)));
                    if name == b"onSubmit"
                        && let Some(form) = class.and_then(|class| form(codebase, class))
                    {
                        facts.forms.insert(place, form);
                    }
                    let takes = class.map(|class| String::from_utf8_lossy(class.as_bytes()).replace('\\', "."));
                    let waits = matches!(gives.as_deref(), Some(Concrete::Async(_)));
                    let gives = matches!(gives.as_deref(), Some(Concrete::Function(..)));
                    facts.handlers.insert(place, Handler { takes, waits, gives });
                }
            }
            b"bound" if is_enum(held) => {
                facts.printed.insert(place, Printed::Enum);
            }
            b"text" | b"key" | b"bound" | b"attribute" | b"valued" | b"url" | b"flag" => {
                let found = if let Some(Concrete::Nullable(held)) = found {
                    facts.nullable.insert(place);

                    Some(*held)
                } else {
                    found
                };
                facts.printed.insert(place, printed(found.as_ref()));
            }
            _ => {}
        }
    }

    facts
}

fn is_enum(held: &TUnion) -> bool {
    matches!(held.types.as_ref(), [TAtomic::Object(TObject::Enum(_))])
}

fn printed(found: Option<&Concrete>) -> Printed {
    match found {
        Some(Concrete::Value(Type::Text)) => Printed::String,
        Some(Concrete::Value(Type::Int)) => Printed::Int,
        Some(Concrete::Value(Type::Bool)) => Printed::Bool,
        Some(Concrete::Object(instance)) if instance.class == b"sharp\\text\\html" => Printed::Html,
        _ => Printed::Other,
    }
}

/// The fields a form has for the type, which its constructor takes. None for a class of the browser's own events.
fn form(codebase: &CodebaseMetadata, class: Word) -> Option<Form> {
    let name = String::from_utf8_lossy(class.as_bytes()).into_owned();
    if name.starts_with("Sharp\\Browser\\") {
        return None;
    }
    let constructor = codebase.get_declaring_method(class, word("__construct"))?;
    let fields = constructor.parameters.iter().map(|parameter| {
        let name = String::from_utf8_lossy(parameter.name.0.as_bytes()).trim_start_matches('$').to_owned();
        let may_lack = parameter.flags.has_default()
            || parameter.type_metadata.as_ref().is_some_and(|declared| declared.type_union.accepts_null());

        (name, !may_lack)
    });

    Some(Form { name: name.rsplit('\\').next().unwrap_or_default().to_owned(), fields: fields.collect() })
}

/// The name of the class of what the function takes.
fn taken(function: &TUnion) -> Option<Word> {
    let [TAtomic::Callable(TCallable::Signature(signature))] = function.types.as_ref() else {
        return None;
    };

    Some(signature.get_parameters().first()?.get_type_signature()?.get_single_named_object()?.name)
}
