//! Writes a checked program in the middle form. It refuses each construct it does not compile yet, so no program runs
//! with part of its source left out.

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::module::BindingValueMetadata;
use mago_codex::metadata::module::ModuleKind;
use mago_names::PROGRAM_ENTRY;
use mago_sharp_bridge::CheckedProgram;
use mago_span::HasSpan;
use mago_syntax::cst::Access;
use mago_syntax::cst::Call;
use mago_syntax::cst::Class;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::MethodCall;
use mago_syntax::cst::Statement;
use mago_word::word;

use crate::mir;

const CONSOLE: &str = "Sharp\\IO\\Console";
const SYSTEM_CONSOLE: &str = "Sharp\\IO\\SystemConsole";

/// What the front end does not compile yet, and the file and offset that write it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported {
    pub file: String,
    pub offset: u32,
    pub construct: &'static str,
}

impl std::fmt::Display for Unsupported {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} at offset {}: {} is not compiled yet.", self.file, self.offset, self.construct)
    }
}

/// The program that runs the `main` method of the class `checked` declares.
///
/// # Errors
///
/// Returns the first construct that is not compiled yet.
pub fn lower(checked: &CheckedProgram<'_>, codebase: &CodebaseMetadata) -> Result<mir::Program, Unsupported> {
    let front = Front { checked, codebase };
    let statements = checked.program().statements.as_slice();
    let Some(class) = front.entry_class(statements)? else {
        return Err(front.unsupported(0, "A program with no class that has a `main` method"));
    };
    let main = front.main(class)?;

    Ok(mir::Program { functions: vec![main], main: mir::FunctionId(0) })
}

struct Front<'program, 'check> {
    checked: &'check CheckedProgram<'program>,
    codebase: &'check CodebaseMetadata,
}

impl<'program> Front<'program, '_> {
    fn unsupported(&self, offset: u32, construct: &'static str) -> Unsupported {
        Unsupported { file: String::from_utf8_lossy(&self.checked.file().name).into_owned(), offset, construct }
    }

    fn entry_class(
        &self,
        statements: &'program [Statement<'program>],
    ) -> Result<Option<&'program Class<'program>>, Unsupported> {
        let mut entry = None;
        for statement in statements {
            let found = match statement {
                Statement::Namespace(namespace) => self.entry_class(namespace.statements().as_slice())?,
                Statement::Class(class) if main_of(class).is_some() => Some(class),
                Statement::Use(_) => None,
                _ => return Err(self.unsupported(statement.span().start.offset, "This declaration")),
            };
            entry = entry.or(found);
        }

        Ok(entry)
    }

    /// The `main` method of `class`, whose constructor only takes the console.
    fn main(&self, class: &'program Class<'program>) -> Result<mir::Function, Unsupported> {
        let mut statements = Vec::new();
        for member in &class.members {
            let offset = member.span().start.offset;
            let ClassLikeMember::Method(method) = member else {
                return Err(self.unsupported(offset, "A member that is not a method"));
            };
            let MethodBody::Concrete(body) = &method.body else {
                return Err(self.unsupported(offset, "A method with no body"));
            };
            if method.name.value == PROGRAM_ENTRY.as_bytes() {
                if !method.parameter_list.parameters.is_empty() {
                    return Err(self.unsupported(offset, "A `main` method with parameters"));
                }
                for statement in &body.statements {
                    statements.push(self.statement(statement)?);
                }
            } else {
                if method.name.value != class.name.value || !body.statements.is_empty() {
                    return Err(self.unsupported(offset, "A method other than `main`"));
                }
                self.console_parameters(method)?;
            }
        }
        let class_name = String::from_utf8_lossy(class.name.value);

        Ok(mir::Function { name: format!("{class_name}::{PROGRAM_ENTRY}").into_bytes(), body: statements })
    }

    fn console_parameters(&self, constructor: &Method<'_>) -> Result<(), Unsupported> {
        for parameter in &constructor.parameter_list.parameters {
            let offset = parameter.span().start.offset;
            let is_console = matches!(&parameter.hint, Some(Hint::Identifier(name))
                if self.checked.names().get(name).eq_ignore_ascii_case(CONSOLE.as_bytes()));
            if !is_console || parameter.default_value.is_some() {
                return Err(self.unsupported(offset, "A constructor parameter other than a `Console`"));
            }
        }

        Ok(())
    }

    fn statement(&self, statement: &Statement<'_>) -> Result<mir::Statement, Unsupported> {
        let offset = statement.span().start.offset;
        let Statement::Expression(statement) = statement else {
            return Err(self.unsupported(offset, "This statement"));
        };
        let Expression::Call(Call::Method(call)) = statement.expression else {
            return Err(self.unsupported(offset, "An expression statement that is not a method call"));
        };

        self.write_line(statement.expression, call).map(mir::Statement::Call)
    }

    fn write_line(&self, expression: &Expression<'_>, call: &MethodCall<'_>) -> Result<mir::Call, Unsupported> {
        let offset = call.arrow.start.offset;
        let target = self.checked.types().call_target(expression);
        let writes_line = target.is_some_and(|target| {
            target.class.as_bytes().eq_ignore_ascii_case(CONSOLE.as_bytes()) && target.name.as_bytes() == b"writeLine"
        });
        if !writes_line || !matches!(call.object, Expression::Access(Access::Property(_))) {
            return Err(self.unsupported(offset, "A call other than `Console.writeLine` on a property"));
        }
        self.system_console(offset)?;
        let mut arguments = call.argument_list.arguments.iter();
        match (arguments.next().map(|argument| argument.value()), arguments.next()) {
            (Some(Expression::Literal(Literal::String(text))), None) => match text.value {
                Some(value) => Ok(mir::Call::WriteLine(value.to_vec())),
                None => Err(self.unsupported(offset, "A string with no value")),
            },
            _ => Err(self.unsupported(offset, "An argument that is not one string literal")),
        }
    }

    /// Refuses a project whose modules give `Console` anything but `SystemConsole`.
    fn system_console(&self, offset: u32) -> Result<(), Unsupported> {
        let console = self.codebase.class_key(word(CONSOLE.as_bytes()));
        let system = SYSTEM_CONSOLE.as_bytes();
        let rebound = self
            .codebase
            .modules
            .iter()
            .filter(|module| module.kind != ModuleKind::Test)
            .flat_map(|module| &module.bindings)
            .filter(|binding| binding.service_id == console)
            .any(|binding| {
                !matches!(binding.value, BindingValueMetadata::Class(class, _)
                    if class.as_bytes().eq_ignore_ascii_case(system))
            });
        if rebound {
            return Err(self.unsupported(offset, "A `Console` other than `SystemConsole`"));
        }

        Ok(())
    }
}

fn main_of<'program>(class: &'program Class<'program>) -> Option<&'program Method<'program>> {
    class.members.iter().find_map(|member| match member {
        ClassLikeMember::Method(method) if method.name.value == PROGRAM_ENTRY.as_bytes() => Some(method),
        _ => None,
    })
}
