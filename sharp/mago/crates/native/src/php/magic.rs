//! PHP's magic constants, whose values the place that writes each one gives.

use mago_span::HasSpan;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::MagicConstant;
use mago_syntax::cst::Statement;

use super::Front;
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
        let class = self.classes.get(self.class).map_or(&[][..], |class| class.full);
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
                let name = held.filter(|_| written_in_trait).map_or(&[][..], |held| held.full);

                text(name)
            }
            MagicConstant::Function(_) | MagicConstant::Method(_) => {
                let members = held.map_or(&[][..], |held| held.members);
                let method = members.iter().find_map(|member| match member {
                    ClassLikeMember::Method(method) => {
                        let span = method.span();
                        around(span.start.offset, span.end.offset).then_some(method.name.value)
                    }
                    _ => None,
                });
                let function = self.functions.iter().find(|function| {
                    let span = function.span();
                    around(span.start.offset, span.end.offset)
                });
                match (method, function) {
                    (Some(method), _) if matches!(constant, MagicConstant::Method(_)) => {
                        let class = held.map_or(&[][..], |held| held.full);
                        text(&[class, b"::", method].concat())
                    }
                    (Some(method), _) => text(method),
                    (None, Some(function)) => text(function.name.value),
                    (None, None) => text(b""),
                }
            }
            MagicConstant::Property(_) => return self.refuse(constant, "`__PROPERTY__`"),
        })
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

/// The value of a constant the language gives every program.
pub(super) fn constant(name: &[u8]) -> Option<(mir::Expression, mir::Type)> {
    let text = |bytes: &[u8]| Some((mir::Expression::Text(bytes.to_vec()), mir::Type::Text));
    let float = |value: f64| Some((mir::Expression::Float(value), mir::Type::Float));
    let int = match name {
        b"PHP_EOL" => return text(b"\n"),
        b"DIRECTORY_SEPARATOR" => return text(b"/"),
        b"PATH_SEPARATOR" => return text(b":"),
        b"NAN" => return float(f64::NAN),
        b"INF" => return float(f64::INFINITY),
        b"M_PI" => return float(std::f64::consts::PI),
        b"PHP_FLOAT_EPSILON" => return float(f64::EPSILON),
        b"PHP_FLOAT_MAX" => return float(f64::MAX),
        b"PHP_FLOAT_MIN" => return float(f64::MIN_POSITIVE),
        b"PHP_INT_MAX" => i64::MAX,
        b"PHP_INT_MIN" => i64::MIN,
        b"PHP_INT_SIZE" => 8,
        b"E_ERROR" => 1,
        b"E_WARNING" => 2,
        b"E_PARSE" => 4,
        b"E_NOTICE" => 8,
        b"E_CORE_ERROR" => 16,
        b"E_CORE_WARNING" => 32,
        b"E_COMPILE_ERROR" => 64,
        b"E_COMPILE_WARNING" => 128,
        b"E_USER_ERROR" => 256,
        b"E_USER_WARNING" => 512,
        b"E_USER_NOTICE" => 1024,
        b"E_RECOVERABLE_ERROR" => 0x1000,
        b"E_DEPRECATED" => 0x2000,
        b"E_USER_DEPRECATED" => 0x4000,
        b"E_ALL" => 0x77FF,
        b"JSON_PRETTY_PRINT" => 128,
        b"JSON_UNESCAPED_SLASHES" => 64,
        b"JSON_UNESCAPED_UNICODE" => 256,
        b"JSON_THROW_ON_ERROR" => 0x0040_0000,
        b"JSON_FORCE_OBJECT" => 16,
        b"JSON_HEX_TAG" => 1,
        b"JSON_HEX_AMP" => 2,
        b"JSON_HEX_APOS" => 4,
        b"JSON_HEX_QUOT" => 8,
        b"JSON_NUMERIC_CHECK" => 32,
        b"JSON_PRESERVE_ZERO_FRACTION" => 1024,
        b"JSON_PARTIAL_OUTPUT_ON_ERROR" => 512,
        b"ENT_QUOTES" => 3,
        b"ENT_NOQUOTES" => 0,
        b"ENT_COMPAT" => 2,
        b"ENT_HTML5" => 48,
        b"ENT_SUBSTITUTE" => 8,
        b"SORT_REGULAR" => 0,
        b"SORT_NUMERIC" => 1,
        b"SORT_STRING" => 2,
        b"COUNT_RECURSIVE" => 1,
        b"PHP_FLOAT_DIG" => 15,
        b"SEEK_SET" => 0,
        b"SEEK_CUR" => 1,
        b"SEEK_END" => 2,
        _ => return None,
    };

    Some((mir::Expression::Int(int), mir::Type::Int))
}
