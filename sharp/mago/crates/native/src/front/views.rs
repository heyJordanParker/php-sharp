//! What the class a view lowers to says of the values the view prints, for the class the browser runs.

use mago_codex::metadata::CodebaseMetadata;
use mago_database::markup::Facts;
use mago_database::markup::Handler;
use mago_database::markup::Printed;
use mago_sharp_bridge::CheckedProgram;
use mago_span::HasSpan;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Node;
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
        let found = front.concrete(checked.types().expression_type(value), &[]);
        let place = checked.file().contents_offset(value.span().start.offset, false) as usize;
        match name {
            b"on" | b"onAny" | b"onMouse" | b"onKey" | b"onSubmit" | b"attach" => {
                if let Some(Concrete::Function(gives, takes, _)) = found {
                    let takes = takes.first().and_then(|event| front.written_name(event));
                    let waits = matches!(gives.as_deref(), Some(Concrete::Async(_)));
                    let gives = matches!(gives.as_deref(), Some(Concrete::Function(..)));
                    facts.handlers.insert(place, Handler { takes, waits, gives });
                }
            }
            b"text" | b"key" | b"bound" | b"attribute" => {
                facts.printed.insert(place, printed(found.as_ref()));
            }
            _ => {}
        }
    }

    facts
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

impl Front<'_, '_> {
    /// The name of the class of the type, as its declaration writes it.
    fn written_name(&self, found: &Concrete) -> Option<String> {
        let Concrete::Object(instance) = found else {
            return None;
        };
        let declared = self.codebase.get_class_like(word(&instance.class))?;

        Some(String::from_utf8_lossy(declared.original_name.as_bytes()).replace('\\', "."))
    }
}
