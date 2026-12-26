//! PHP's magic constants, whose values the place that writes each one gives.

use mago_span::HasSpan;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::MagicConstant;
use mago_syntax::cst::Method;
use mago_syntax::cst::Statement;

use super::Front;
use super::guarded;
use crate::constants;
use crate::constants::Constant;
use crate::front::Unsupported;
use crate::mir;

/// What a text `eval` runs is called after, so `__DIR__` is the folder of the code that ran it.
pub const EVALUATED: &str = " : eval()'d code";

/// Where a namespace is written in the file being written, and its name.
pub(super) type Namespace = (u32, u32, Vec<u8>);

/// The namespaces among a file's top statements.
pub(super) fn namespaces(statements: &[Statement<'_>]) -> Vec<Namespace> {
    let found = statements.iter().filter_map(|statement| match statement {
        Statement::Namespace(namespace) => {
            let span = namespace.span();
            let name = namespace.name.as_ref().map_or_else(Vec::new, |name| name.value().to_vec());

            Some((span.start.offset, span.end.offset, name))
        }
        _ => None,
    });

    found.collect()
}

impl Front<'_> {
    /// What a magic constant gives where it is written.
    pub(super) fn magic_constant(
        &self,
        constant: &MagicConstant<'_>,
    ) -> Result<(mir::Expression, mir::Type), Unsupported> {
        let held = self.classes.get(self.text);
        let file = held.map_or(self.file, |held| held.file);
        let text = |value: &[u8]| (mir::Expression::Text(value.to_vec()), mir::Type::Text);
        let class = self.classes.get(self.class).map_or(&[][..], |class| guarded::shown(class.full));
        let at = constant.span().start.offset;
        let around = |start: u32, end: u32| start <= at && at < end;

        Ok(match constant {
            MagicConstant::Line(_) => (mir::Expression::Int(i64::from(self.line_of(constant))), mir::Type::Int),
            MagicConstant::File(_) => text(file.as_bytes()),
            MagicConstant::Directory(_) => text(folder(file).as_bytes()),
            MagicConstant::Namespace(_) => {
                let found = self.namespaces.iter().find(|(start, end, _)| around(*start, *end));
                match found {
                    Some((_, _, name)) => text(name),
                    None => {
                        let full = self.classes.get(self.text).map_or(&[][..], |class| class.full);
                        text(full.iter().rposition(|byte| *byte == b'\\').map_or(&[][..], |at| &full[..at]))
                    }
                }
            }
            // The code of a text outside its own classes is in the class of the method that runs it.
            MagicConstant::Class(_) if self.script && class.is_empty() => {
                let word = mir::Expression::Text(b"__class__".to_vec());

                (mir::Expression::Runtime("sharp_class_name", mir::Type::Mixed, vec![word]), mir::Type::Mixed)
            }
            MagicConstant::Class(_) => text(class),
            MagicConstant::Trait(_) => {
                let written_in_trait = self.text != self.class;
                let name = held.filter(|_| written_in_trait).map_or(&[][..], |held| guarded::shown(held.full));

                text(name)
            }
            MagicConstant::Function(_) | MagicConstant::Method(_) => {
                let members = held.map_or(&[][..], |held| held.members);
                let method = members.iter().find_map(|member| match member {
                    ClassLikeMember::Method(method) => {
                        let span = method.span();
                        around(span.start.offset, span.end.offset).then_some(method)
                    }
                    _ => None,
                });
                let method = method.map(|method| self.written_name(method));
                let function = self.functions.iter().rev().find(|function| {
                    let span = function.span();
                    around(span.start.offset, span.end.offset)
                });
                match (method, function) {
                    (Some(method), _) if matches!(constant, MagicConstant::Method(_)) => {
                        let class = held.map_or(&[][..], |held| guarded::shown(held.full));
                        text(&[class, b"::", method].concat())
                    }
                    (Some(method), _) => text(method),
                    (None, Some(function)) => text(function.name.value),
                    (None, None) => text(b""),
                }
            }
            MagicConstant::Property(_) if self.script => text(&self.hook_property()),
            MagicConstant::Property(_) => return self.refuse(constant, "`__PROPERTY__`"),
        })
    }
}

impl<'program> super::Front<'program> {
    /// The name the method's declaration writes, which a trait's method keeps where `as` gives it another.
    fn written_name(&self, method: &Method<'program>) -> &'program [u8] {
        let held = self.classes.get(self.text);
        let declaring = held.and_then(|held| self.class_named(guarded::shown(held.full)));
        let members = declaring.map_or(&[][..], |at| self.classes[at].members);
        let written = members.iter().find_map(|member| match member {
            ClassLikeMember::Method(written) if written.name.span == method.name.span => Some(written.name.value),
            _ => None,
        });

        written.unwrap_or(method.name.value)
    }
}

/// The folder of the file, which for the text of an `eval` is the folder of the file that runs it.
fn folder(file: &str) -> &str {
    let file = match file.strip_suffix(EVALUATED) {
        Some(run) => run.rsplit_once('(').map_or(run, |(file, _)| file),
        None => file,
    };

    file.rsplit_once('/').map_or(".", |(folder, _)| if folder.is_empty() { "/" } else { folder })
}

/// The value of a constant PHP gives every program, or none for another.
pub(super) fn constant(name: &[u8]) -> Option<(mir::Expression, mir::Type)> {
    Some(match constants::constant(name)? {
        Constant::Null => return None,
        Constant::Bool(value) => (mir::Expression::Bool(value), mir::Type::Bool),
        Constant::Int(value) => (mir::Expression::Int(value), mir::Type::Int),
        Constant::Float(value) => (mir::Expression::Float(value), mir::Type::Float),
        Constant::Text(value) => (mir::Expression::Text(value.to_vec()), mir::Type::Text),
    })
}
