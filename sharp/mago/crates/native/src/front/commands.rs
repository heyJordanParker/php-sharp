//! The calls of `Internal` that `Commands` records the command it runs by, and runs it by, spec section 29.

use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Tables;
use super::Unsupported;
use super::function_type;
use crate::mir;
use crate::mir::Type;

pub(super) const COMMANDS: &[u8] = b"sharp\\commandline\\commands";

/// The captured values of the recorded command: the handler, then the options it takes.
const HANDLER: usize = 0;
const OPTIONS: usize = 1;

impl Front<'_, '_> {
    /// What a call `Commands` makes of one of these natives gives, or none for any other call.
    pub(super) fn command_native(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        name: &[u8],
        taken: &[&Expression<'_>],
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let is_commands = body.this.as_ref().is_some_and(|(_, instance)| instance.class == COMMANDS);
        if !is_commands {
            return Ok(None);
        }
        // The command recorded, as the function that runs it.
        let recorded = function_type((Vec::new(), Some(Type::Async)));
        match (name, taken) {
            (b"endpoint", [handler, options]) => {
                let kinds = vec![self.type_of(body, handler)?, Type::Object];
                let values = [self.expression(body, handler)?, self.expression(body, options)?];
                let command = run_later(body.tables, kinds, values);
                let (statics, held) = held_command(body.tables, recorded);

                Ok(Some(mir::Expression::SetField(Box::new(held), statics, 0, Box::new(command))))
            }
            (b"runCommand", []) => {
                let (statics, held) = held_command(body.tables, recorded);
                let command = mir::Expression::Field(Box::new(held), statics, 0);
                let running = mir::Expression::Invoke(0, Some(Type::Async), vec![command]);

                Ok(Some(mir::Expression::Await(Box::new(running), Some(Type::Object))))
            }
            _ => self.refuse(expression, "A call of a command with other arguments"),
        }
    }
}

/// The object that holds the recorded command, and its class.
fn held_command(tables: &Tables, recorded: Type) -> (mir::ClassId, mir::Expression) {
    let statics = tables.add_held_class(b"command", vec![recorded]);

    (statics, mir::Expression::Statics(statics))
}

/// A function of no parameters that calls the handler with the options.
fn run_later(tables: &Tables, kinds: Vec<Type>, values: [mir::Expression; 2]) -> mir::Expression {
    let number = tables.number_function();
    let class = tables.add_class(b"lambda", kinds, Some(number));
    let closure = mir::Local(0);
    let read = |field| mir::Expression::Field(Box::new(mir::Expression::Local(closure)), class, field);
    let call = mir::Expression::Invoke(0, Some(Type::Async), vec![read(HANDLER), read(OPTIONS)]);
    tables.write_function(
        number,
        mir::Function {
            name: b"lambda".to_vec(),
            parameters: 1,
            locals: vec![Type::Object],
            returns: Some(Type::Async),
            asynchronous: false,
            yields: None,
            body: vec![mir::Statement::Return(Some(call))],
        },
    );
    let values = values.into_iter().enumerate().collect();

    mir::Expression::Initialize(Box::new(mir::Expression::Allocate(class)), class, values)
}
