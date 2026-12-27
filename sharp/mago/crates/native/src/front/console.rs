//! The calls of `Internal` that reach sharp/runtime's console and the terminal the person is at, which the native
//! `SystemConsole` makes.

use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Unsupported;
use super::processes::paused_until;
use crate::mir;
use crate::mir::Type;

impl Front<'_, '_> {
    /// What a call of one of the natives of the console gives, or none for any other native.
    pub(super) fn console_native(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        name: &[u8],
        taken: &[&Expression<'_>],
    ) -> Result<Option<mir::Expression>, Unsupported> {
        const TEXT: &[Type] = &[Type::Text];
        const INT: &[Type] = &[Type::Int];
        const BOOL: &[Type] = &[Type::Bool];
        let (symbol, gives, parameters): (_, _, &[Type]) = match name {
            b"consoleWrite" => ("sharp_console_write_text", Type::Bool, TEXT),
            b"consoleWriteError" => ("sharp_console_write_error", Type::Bool, TEXT),
            b"consoleWriteBytes" => ("sharp_console_write_bytes", Type::Bool, TEXT),
            b"consoleReady" => ("sharp_console_ready", Type::Bool, INT),
            b"consoleReadLine" => ("sharp_console_read_line", Type::Text, &[]),
            b"consoleReadChunk" => ("sharp_console_read_chunk", Type::Text, &[]),
            b"consoleInputIsRedirected" => ("sharp_console_input_is_redirected", Type::Bool, &[]),
            b"consoleOutputIsRedirected" => ("sharp_console_output_is_redirected", Type::Bool, &[]),
            b"consoleErrorIsRedirected" => ("sharp_console_error_is_redirected", Type::Bool, &[]),
            b"consoleColumns" => ("sharp_console_columns", Type::Int, &[]),
            b"consoleRows" => ("sharp_console_rows", Type::Int, &[]),
            b"consoleRaw" => ("sharp_console_raw", Type::Bool, BOOL),
            b"consoleScreen" => ("sharp_console_screen", Type::Bool, BOOL),
            b"consoleResized" => ("sharp_console_resized", Type::Bool, &[]),
            b"consoleTakeKey" => ("sharp_console_take_key", Type::Text, &[]),
            b"consoleKeyName" => ("sharp_console_key_name", Type::Text, TEXT),
            b"consoleDraw" => ("sharp_console_draw", Type::Bool, TEXT),
            b"consoleInterrupt" => ("sharp_console_interrupt", Type::Bool, &[]),
            _ => return Ok(None),
        };
        if taken.len() != parameters.len() {
            return self.refuse(expression, "A call of the console with other arguments");
        }
        let mut values = Vec::with_capacity(taken.len());
        for (value, kind) in taken.iter().zip(parameters) {
            values.push(self.expression_as(body, value, Some(*kind))?);
        }
        let call = mir::Expression::Runtime(symbol, gives, values);

        Ok(Some(if name == b"consoleReady" { paused_until(call, Vec::new()) } else { call }))
    }
}
