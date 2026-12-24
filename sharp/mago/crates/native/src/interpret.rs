//! Runs the middle form as it is, for code that is made while a program runs.

#![expect(clippy::float_arithmetic, reason = "these are the running program's own `float`s")]

use std::io::Write;

use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Part;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;

/// Runs the program's `main` and writes what it prints to `output`. Gives `main`'s exit code.
///
/// A value of an `int`, a `float` or a `bool` is one word, as it is in compiled code.
///
/// # Errors
///
/// Returns the exception that ends the program, or the first construct that is not interpreted yet.
pub fn run(program: &Program, output: &mut impl Write) -> Result<i64, String> {
    let mut interpreter = Interpreter { program, output };

    interpreter.call(program.main, &[]).map(int)
}

struct Interpreter<'program, W> {
    program: &'program Program,
    output: &'program mut W,
}

/// How a statement leaves the statements around it.
enum Flow {
    Next,
    Break,
    Continue,
    Return(u64),
}

const fn int(word: u64) -> i64 {
    word.cast_signed()
}

const fn float(word: u64) -> f64 {
    f64::from_bits(word)
}

impl<W: Write> Interpreter<'_, W> {
    fn call(&mut self, function: FunctionId, arguments: &[u64]) -> Result<u64, String> {
        let program = self.program;
        let function = program.functions.get(function.0).ok_or("A call of no function")?;
        let mut locals = vec![0; function.locals.len()];
        locals.get_mut(..arguments.len()).ok_or("A call with too many arguments")?.copy_from_slice(arguments);
        match self.statements(&function.body, &mut locals)? {
            Flow::Return(value) => Ok(value),
            Flow::Next | Flow::Break | Flow::Continue => Ok(0),
        }
    }

    fn statements(&mut self, statements: &[Statement], locals: &mut [u64]) -> Result<Flow, String> {
        for statement in statements {
            match self.statement(statement, locals)? {
                Flow::Next => {}
                leave => return Ok(leave),
            }
        }

        Ok(Flow::Next)
    }

    fn statement(&mut self, statement: &Statement, locals: &mut [u64]) -> Result<Flow, String> {
        match statement {
            Statement::Set(local, value) => {
                let value = self.value(value, locals)?;
                write(locals, *local, value)?;
            }
            Statement::Evaluate(value) => {
                self.value(value, locals)?;
            }
            Statement::WriteLine(parts) => {
                let mut line = Vec::new();
                for part in parts {
                    match part {
                        Part::Text(text) => line.extend_from_slice(text),
                        Part::Int(value) => {
                            let value = int(self.value(value, locals)?);
                            line.extend_from_slice(value.to_string().as_bytes());
                        }
                        Part::Value(_) => return Err("A printed value is not interpreted yet".to_owned()),
                    }
                }
                line.push(b'\n');
                self.output.write_all(&line).map_err(|error| error.to_string())?;
            }
            Statement::If { condition, then, otherwise } => {
                let branch = if self.value(condition, locals)? == 0 { otherwise } else { then };
                return self.statements(branch, locals);
            }
            Statement::Loop { condition, body, step, test_first } => {
                let mut tested = *test_first;
                loop {
                    if tested && self.value(condition, locals)? == 0 {
                        break;
                    }
                    tested = true;
                    match self.statements(body, locals)? {
                        Flow::Next | Flow::Continue => {}
                        Flow::Break => break,
                        leave @ Flow::Return(_) => return Ok(leave),
                    }
                    self.statements(step, locals)?;
                }
            }
            Statement::Break => return Ok(Flow::Break),
            Statement::Continue => return Ok(Flow::Continue),
            Statement::Return(value) => {
                let value = match value {
                    Some(value) => self.value(value, locals)?,
                    None => 0,
                };
                return Ok(Flow::Return(value));
            }
            _ => return Err("This statement is not interpreted yet".to_owned()),
        }

        Ok(Flow::Next)
    }

    fn value(&mut self, expression: &Expression, locals: &mut [u64]) -> Result<u64, String> {
        Ok(match expression {
            Expression::Int(value) => value.cast_unsigned(),
            Expression::Float(value) => value.to_bits(),
            Expression::Bool(value) => u64::from(*value),
            Expression::Local(local) => read(locals, *local)?,
            Expression::Assign(local, value) => {
                let value = self.value(value, locals)?;
                write(locals, *local, value)?;
                value
            }
            Expression::Replace(local, value) => {
                let value = self.value(value, locals)?;
                let old = read(locals, *local)?;
                write(locals, *local, value)?;
                old
            }
            Expression::Then(first, second) => {
                self.value(first, locals)?;
                self.value(second, locals)?
            }
            Expression::Unary(operator, value) => {
                let value = self.value(value, locals)?;
                match operator {
                    Unary::NegateInt => int(value).checked_neg().ok_or_else(overflow)?.cast_unsigned(),
                    Unary::NegateFloat => (-float(value)).to_bits(),
                    Unary::Not => value ^ 1,
                    Unary::BitwiseNot => !value,
                    Unary::SquareRoot => float(value).sqrt().to_bits(),
                }
            }
            Expression::Binary(operator, kind, lhs, rhs) => {
                let lhs = self.value(lhs, locals)?;
                let rhs = self.value(rhs, locals)?;
                match kind {
                    Type::Int | Type::Bool => integers(*operator, int(lhs), int(rhs))?,
                    Type::Float => floats(*operator, float(lhs), float(rhs))?,
                    _ => return Err("An operator on this type is not interpreted yet".to_owned()),
                }
            }
            Expression::And(lhs, rhs) => match self.value(lhs, locals)? {
                0 => 0,
                _ => self.value(rhs, locals)?,
            },
            Expression::Or(lhs, rhs) => match self.value(lhs, locals)? {
                0 => self.value(rhs, locals)?,
                _ => 1,
            },
            Expression::Conditional(condition, then, otherwise) => {
                let branch = if self.value(condition, locals)? == 0 { otherwise } else { then };
                self.value(branch, locals)?
            }
            Expression::Call(function, arguments) => {
                let arguments =
                    arguments.iter().map(|argument| self.value(argument, locals)).collect::<Result<Vec<_>, _>>()?;
                self.call(*function, &arguments)?
            }
            Expression::IntToFloat(value) => (int(self.value(value, locals)?) as f64).to_bits(),
            Expression::At(_, value) => self.value(value, locals)?,
            _ => return Err("This expression is not interpreted yet".to_owned()),
        })
    }
}

fn read(locals: &[u64], local: Local) -> Result<u64, String> {
    locals.get(local.0).copied().ok_or_else(|| "A read of no local".to_owned())
}

fn write(locals: &mut [u64], local: Local, value: u64) -> Result<(), String> {
    *locals.get_mut(local.0).ok_or("A write to no local")? = value;

    Ok(())
}

fn overflow() -> String {
    "OverflowException".to_owned()
}

fn integers(operator: Binary, lhs: i64, rhs: i64) -> Result<u64, String> {
    let divided = |result: Option<i64>| match rhs {
        0 => Err("DivideByZeroException".to_owned()),
        _ => result.ok_or_else(overflow),
    };
    let value = match operator {
        Binary::Add => lhs.checked_add(rhs).ok_or_else(overflow)?,
        Binary::Subtract => lhs.checked_sub(rhs).ok_or_else(overflow)?,
        Binary::Multiply => lhs.checked_mul(rhs).ok_or_else(overflow)?,
        Binary::Divide => divided(lhs.checked_div(rhs))?,
        Binary::Remainder => divided(Some(lhs.checked_rem(rhs).unwrap_or(0)))?,
        Binary::Equal => i64::from(lhs == rhs),
        Binary::NotEqual => i64::from(lhs != rhs),
        Binary::Less => i64::from(lhs < rhs),
        Binary::LessOrEqual => i64::from(lhs <= rhs),
        Binary::Greater => i64::from(lhs > rhs),
        Binary::GreaterOrEqual => i64::from(lhs >= rhs),
        Binary::Compare => lhs.cmp(&rhs) as i64,
        Binary::BitwiseAnd => lhs & rhs,
        Binary::BitwiseOr => lhs | rhs,
        Binary::BitwiseXor => lhs ^ rhs,
        Binary::ShiftLeft | Binary::ShiftRight => return Err("A shift is not interpreted yet".to_owned()),
    };

    Ok(value.cast_unsigned())
}

fn floats(operator: Binary, lhs: f64, rhs: f64) -> Result<u64, String> {
    Ok(match operator {
        Binary::Add => (lhs + rhs).to_bits(),
        Binary::Subtract => (lhs - rhs).to_bits(),
        Binary::Multiply => (lhs * rhs).to_bits(),
        Binary::Equal => u64::from(lhs == rhs),
        Binary::NotEqual => u64::from(lhs != rhs),
        Binary::Less => u64::from(lhs < rhs),
        Binary::LessOrEqual => u64::from(lhs <= rhs),
        Binary::Greater => u64::from(lhs > rhs),
        Binary::GreaterOrEqual => u64::from(lhs >= rhs),
        _ => return Err("This operator on `float`s is not interpreted yet".to_owned()),
    })
}
