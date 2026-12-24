//! Runs the middle form without compiling it to machine code, for code that is made while a program runs.
//!
//! Each function becomes a list of instructions over numbered registers, its locals first, which one loop runs.

#![expect(clippy::float_arithmetic, reason = "these are the running program's own `float`s")]

use std::io::Write;

use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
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
    let codes = program.functions.iter().map(Code::of).collect::<Result<Vec<_>, _>>()?;

    execute(&codes, program.main.0, output).map(u64::cast_signed)
}

type Register = u32;

#[derive(Clone, Copy)]
enum Instruction<'program> {
    Set {
        to: Register,
        word: u64,
    },
    Copy {
        to: Register,
        from: Register,
    },
    Unary {
        operator: Unary,
        to: Register,
        from: Register,
    },
    ToFloat {
        to: Register,
        from: Register,
    },
    Int {
        operator: Binary,
        to: Register,
        left: Register,
        right: Register,
    },
    IntWith {
        operator: Binary,
        to: Register,
        left: Register,
        right: i64,
    },
    Float {
        operator: Binary,
        to: Register,
        left: Register,
        right: Register,
    },
    Jump {
        to: usize,
    },
    JumpIfZero {
        value: Register,
        to: usize,
    },
    JumpUnless {
        operator: Binary,
        left: Register,
        right: Register,
        to: usize,
    },
    JumpUnlessWith {
        operator: Binary,
        left: Register,
        right: i64,
        to: usize,
    },
    /// Calls the function, whose registers start at `first`, where its arguments are.
    Call {
        function: usize,
        first: Register,
        to: Register,
    },
    Return {
        value: Register,
    },
    Text {
        text: &'program [u8],
    },
    Number {
        value: Register,
    },
    EndLine,
}

/// One function's instructions.
struct Code<'program> {
    instructions: Vec<Instruction<'program>>,
    registers: usize,
}

struct Writer<'program> {
    instructions: Vec<Instruction<'program>>,
    /// The first free register, and the most ever taken.
    next: u32,
    most: u32,
    /// The jumps of each open loop's `break`s and `continue`s, which get their place once it is known.
    loops: Vec<(Vec<usize>, Vec<usize>)>,
}

impl<'program> Code<'program> {
    fn of(function: &'program Function) -> Result<Self, String> {
        let locals = u32::try_from(function.locals.len()).map_err(|_| "Too many locals")?;
        let mut writer = Writer { instructions: Vec::new(), next: locals, most: locals, loops: Vec::new() };
        writer.statements(&function.body)?;
        let nothing = writer.take();
        writer.instructions.push(Instruction::Set { to: nothing, word: 0 });
        writer.instructions.push(Instruction::Return { value: nothing });

        Ok(Self { instructions: writer.instructions, registers: writer.most as usize })
    }
}

fn register(local: usize) -> Result<Register, String> {
    u32::try_from(local).map_err(|_| "Too many locals".to_owned())
}

/// Whether working the expression out writes a local.
fn writes(expression: &Expression) -> bool {
    match expression {
        Expression::Int(_) | Expression::Float(_) | Expression::Bool(_) | Expression::Local(_) => false,
        Expression::Unary(_, value) | Expression::IntToFloat(value) | Expression::At(_, value) => writes(value),
        Expression::Binary(_, _, left, right) | Expression::And(left, right) | Expression::Or(left, right) => {
            writes(left) || writes(right)
        }
        Expression::Call(_, arguments) => arguments.iter().any(writes),
        _ => true,
    }
}

const fn is_comparison(operator: Binary) -> bool {
    matches!(
        operator,
        Binary::Equal
            | Binary::NotEqual
            | Binary::Less
            | Binary::LessOrEqual
            | Binary::Greater
            | Binary::GreaterOrEqual
    )
}

impl<'program> Writer<'program> {
    fn take(&mut self) -> Register {
        let register = self.next;
        self.next += 1;
        self.most = self.most.max(self.next);

        register
    }

    fn here(&self) -> usize {
        self.instructions.len()
    }

    /// Gives each jump at `jumps` its place.
    fn land(&mut self, jumps: &[usize], place: usize) {
        for &jump in jumps {
            if let Some(
                Instruction::Jump { to }
                | Instruction::JumpIfZero { to, .. }
                | Instruction::JumpUnless { to, .. }
                | Instruction::JumpUnlessWith { to, .. },
            ) = self.instructions.get_mut(jump)
            {
                *to = place;
            }
        }
    }

    fn jump(&mut self, instruction: Instruction<'program>) -> usize {
        self.instructions.push(instruction);

        self.here() - 1
    }

    fn statements(&mut self, statements: &'program [Statement]) -> Result<(), String> {
        for statement in statements {
            let mark = self.next;
            self.statement(statement)?;
            self.next = mark;
        }

        Ok(())
    }

    fn statement(&mut self, statement: &'program Statement) -> Result<(), String> {
        match statement {
            Statement::Set(local, value) => self.into_register(value, register(local.0)?)?,
            Statement::Evaluate(value) => {
                let to = self.take();
                self.into_register(value, to)?;
            }
            Statement::WriteLine(parts) => {
                // Each value is worked out before the line starts, so a throw writes no half line.
                let values = parts
                    .iter()
                    .map(|part| match part {
                        Part::Text(text) => Ok(Instruction::Text { text }),
                        Part::Int(value) => Ok(Instruction::Number { value: self.operand(value)? }),
                        Part::Value(_) => Err("A printed value is not interpreted yet".to_owned()),
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                self.instructions.extend(values);
                self.instructions.push(Instruction::EndLine);
            }
            Statement::If { condition, then, otherwise } => {
                let mut no = Vec::new();
                self.unless(condition, &mut no)?;
                self.statements(then)?;
                if otherwise.is_empty() {
                    self.land(&no, self.here());
                } else {
                    let after = self.jump(Instruction::Jump { to: 0 });
                    self.land(&no, self.here());
                    self.statements(otherwise)?;
                    self.land(&[after], self.here());
                }
            }
            Statement::Loop { condition, body, step, test_first } => {
                let first = (!test_first).then(|| self.jump(Instruction::Jump { to: 0 }));
                let test = self.here();
                let mut out = Vec::new();
                self.unless(condition, &mut out)?;
                if let Some(first) = first {
                    self.land(&[first], self.here());
                }
                self.loops.push((Vec::new(), Vec::new()));
                self.statements(body)?;
                let (breaks, continues) = self.loops.pop().unwrap_or_default();
                self.land(&continues, self.here());
                self.statements(step)?;
                self.instructions.push(Instruction::Jump { to: test });
                out.extend(breaks);
                self.land(&out, self.here());
            }
            Statement::Break | Statement::Continue => {
                let jump = self.jump(Instruction::Jump { to: 0 });
                let (breaks, continues) = self.loops.last_mut().ok_or("A `break` in no loop")?;
                if matches!(statement, Statement::Break) { breaks } else { continues }.push(jump);
            }
            Statement::Return(value) => {
                let value = match value {
                    Some(value) => self.operand(value)?,
                    None => {
                        let nothing = self.take();
                        self.instructions.push(Instruction::Set { to: nothing, word: 0 });
                        nothing
                    }
                };
                self.instructions.push(Instruction::Return { value });
            }
            _ => return Err("This statement is not interpreted yet".to_owned()),
        }

        Ok(())
    }

    /// Writes the jumps taken when the condition does not hold, and adds them to `no`.
    fn unless(&mut self, condition: &'program Expression, no: &mut Vec<usize>) -> Result<(), String> {
        let mark = self.next;
        match condition {
            Expression::At(_, inner) => self.unless(inner, no)?,
            Expression::And(left, right) => {
                self.unless(left, no)?;
                self.unless(right, no)?;
            }
            Expression::Or(left, right) => {
                let mut second = Vec::new();
                self.unless(left, &mut second)?;
                let yes = self.jump(Instruction::Jump { to: 0 });
                self.land(&second, self.here());
                self.unless(right, no)?;
                self.land(&[yes], self.here());
            }
            Expression::Binary(operator, Type::Int | Type::Bool, left, right) if is_comparison(*operator) => {
                let first = self.first_operand(left, right)?;
                let jump = if let Expression::Int(right) = **right {
                    Instruction::JumpUnlessWith { operator: *operator, left: first, right, to: 0 }
                } else {
                    let right = self.operand(right)?;
                    Instruction::JumpUnless { operator: *operator, left: first, right, to: 0 }
                };
                no.push(self.jump(jump));
            }
            _ => {
                let value = self.operand(condition)?;
                no.push(self.jump(Instruction::JumpIfZero { value, to: 0 }));
            }
        }
        self.next = mark;

        Ok(())
    }

    /// The register that holds the expression's value: a local's own, or a new one.
    fn operand(&mut self, expression: &'program Expression) -> Result<Register, String> {
        if let Expression::Local(local) = expression {
            return register(local.0);
        }
        let to = self.take();
        self.into_register(expression, to)?;

        Ok(to)
    }

    /// The left operand, copied when the right one writes a local.
    fn first_operand(&mut self, left: &'program Expression, right: &Expression) -> Result<Register, String> {
        if !writes(right) {
            return self.operand(left);
        }
        let to = self.take();
        self.into_register(left, to)?;

        Ok(to)
    }

    fn into_register(&mut self, expression: &'program Expression, to: Register) -> Result<(), String> {
        let mark = self.next;
        match expression {
            Expression::Int(value) => self.instructions.push(Instruction::Set { to, word: value.cast_unsigned() }),
            Expression::Float(value) => self.instructions.push(Instruction::Set { to, word: value.to_bits() }),
            Expression::Bool(value) => self.instructions.push(Instruction::Set { to, word: u64::from(*value) }),
            Expression::Local(local) => {
                self.instructions.push(Instruction::Copy { to, from: register(local.0)? });
            }
            Expression::Assign(local, value) => {
                let local = register(local.0)?;
                self.into_register(value, local)?;
                self.instructions.push(Instruction::Copy { to, from: local });
            }
            Expression::Replace(local, value) => {
                let local = register(local.0)?;
                let new = self.take();
                self.into_register(value, new)?;
                self.instructions.push(Instruction::Copy { to, from: local });
                self.instructions.push(Instruction::Copy { to: local, from: new });
            }
            Expression::Then(first, second) => {
                let unused = self.take();
                self.into_register(first, unused)?;
                self.into_register(second, to)?;
            }
            Expression::Unary(operator, value) => {
                let from = self.operand(value)?;
                self.instructions.push(Instruction::Unary { operator: *operator, to, from });
            }
            Expression::IntToFloat(value) => {
                let from = self.operand(value)?;
                self.instructions.push(Instruction::ToFloat { to, from });
            }
            Expression::Binary(operator, kind, left, right) => {
                let operator = *operator;
                let first = self.first_operand(left, right)?;
                match (kind, &**right) {
                    (Type::Int | Type::Bool, Expression::Int(right)) => {
                        let right = *right;
                        self.instructions.push(Instruction::IntWith { operator, to, left: first, right });
                    }
                    (Type::Int | Type::Bool, _) => {
                        let right = self.operand(right)?;
                        self.instructions.push(Instruction::Int { operator, to, left: first, right });
                    }
                    (Type::Float, _) => {
                        let right = self.operand(right)?;
                        self.instructions.push(Instruction::Float { operator, to, left: first, right });
                    }
                    _ => return Err("An operator on this type is not interpreted yet".to_owned()),
                }
            }
            Expression::And(..) | Expression::Or(..) => {
                let mut no = Vec::new();
                self.unless(expression, &mut no)?;
                self.instructions.push(Instruction::Set { to, word: 1 });
                let after = self.jump(Instruction::Jump { to: 0 });
                self.land(&no, self.here());
                self.instructions.push(Instruction::Set { to, word: 0 });
                self.land(&[after], self.here());
            }
            Expression::Conditional(condition, then, otherwise) => {
                let mut no = Vec::new();
                self.unless(condition, &mut no)?;
                self.into_register(then, to)?;
                let after = self.jump(Instruction::Jump { to: 0 });
                self.land(&no, self.here());
                self.into_register(otherwise, to)?;
                self.land(&[after], self.here());
            }
            Expression::Call(function, arguments) => {
                // The arguments go in the registers past every one taken, which become the callee's first.
                let first = self.next;
                for _ in arguments {
                    self.take();
                }
                for (register, argument) in (first..).zip(arguments) {
                    self.into_register(argument, register)?;
                }
                self.instructions.push(Instruction::Call { function: function.0, first, to });
            }
            Expression::At(_, value) => self.into_register(value, to)?,
            _ => return Err("This expression is not interpreted yet".to_owned()),
        }
        self.next = mark;

        Ok(())
    }
}

/// Where a caller goes on, and where its callee's value goes.
struct Frame {
    function: usize,
    at: usize,
    base: usize,
    to: Register,
}

fn execute(codes: &[Code<'_>], main: usize, output: &mut impl Write) -> Result<u64, String> {
    let mut code = codes.get(main).ok_or("A call of no function")?;
    let mut function = main;
    let mut at = 0;
    let mut base = 0;
    let mut stack = vec![0u64; code.registers];
    let mut frames: Vec<Frame> = Vec::new();
    let mut line = Vec::new();
    macro_rules! read {
        ($register:expr) => {
            *stack.get(base + $register as usize).ok_or("A read of no register")?
        };
    }
    macro_rules! write {
        ($register:expr, $value:expr) => {{
            let value = $value;
            *stack.get_mut(base + $register as usize).ok_or("A write to no register")? = value;
        }};
    }
    loop {
        let instruction = *code.instructions.get(at).ok_or("A run past a function's end")?;
        at += 1;
        match instruction {
            Instruction::Set { to, word } => write!(to, word),
            Instruction::Copy { to, from } => write!(to, read!(from)),
            Instruction::Unary { operator, to, from } => {
                let value = read!(from);
                write!(to, unary(operator, value)?);
            }
            Instruction::ToFloat { to, from } => write!(to, (read!(from).cast_signed() as f64).to_bits()),
            Instruction::Int { operator, to, left, right } => {
                let value = integers(operator, read!(left).cast_signed(), read!(right).cast_signed())?;
                write!(to, value);
            }
            Instruction::IntWith { operator, to, left, right } => {
                let value = integers(operator, read!(left).cast_signed(), right)?;
                write!(to, value);
            }
            Instruction::Float { operator, to, left, right } => {
                let value = floats(operator, f64::from_bits(read!(left)), f64::from_bits(read!(right)))?;
                write!(to, value);
            }
            Instruction::Jump { to } => at = to,
            Instruction::JumpIfZero { value, to } => {
                if read!(value) == 0 {
                    at = to;
                }
            }
            Instruction::JumpUnless { operator, left, right, to } => {
                if !holds(operator, read!(left).cast_signed(), read!(right).cast_signed()) {
                    at = to;
                }
            }
            Instruction::JumpUnlessWith { operator, left, right, to } => {
                if !holds(operator, read!(left).cast_signed(), right) {
                    at = to;
                }
            }
            Instruction::Call { function: callee, first, to } => {
                frames.push(Frame { function, at, base, to });
                code = codes.get(callee).ok_or("A call of no function")?;
                (function, at, base) = (callee, 0, base + first as usize);
                if stack.len() < base + code.registers {
                    stack.resize(base + code.registers, 0);
                }
            }
            Instruction::Return { value } => {
                let value = read!(value);
                let Some(frame) = frames.pop() else {
                    return Ok(value);
                };
                (function, at, base) = (frame.function, frame.at, frame.base);
                code = codes.get(function).ok_or("A return to no function")?;
                write!(frame.to, value);
            }
            Instruction::Text { text } => line.extend_from_slice(text),
            Instruction::Number { value } => {
                let value = read!(value).cast_signed();
                line.extend_from_slice(value.to_string().as_bytes());
            }
            Instruction::EndLine => {
                line.push(b'\n');
                output.write_all(&line).map_err(|error| error.to_string())?;
                line.clear();
            }
        }
    }
}

fn overflow() -> String {
    "OverflowException".to_owned()
}

fn unary(operator: Unary, value: u64) -> Result<u64, String> {
    Ok(match operator {
        Unary::NegateInt => value.cast_signed().checked_neg().ok_or_else(overflow)?.cast_unsigned(),
        Unary::NegateFloat => (-f64::from_bits(value)).to_bits(),
        Unary::Not => value ^ 1,
        Unary::BitwiseNot => !value,
        Unary::SquareRoot => f64::from_bits(value).sqrt().to_bits(),
    })
}

#[inline]
fn holds(operator: Binary, left: i64, right: i64) -> bool {
    match operator {
        Binary::Equal => left == right,
        Binary::NotEqual => left != right,
        Binary::Less => left < right,
        Binary::LessOrEqual => left <= right,
        Binary::Greater => left > right,
        _ => left >= right,
    }
}

#[inline]
fn integers(operator: Binary, left: i64, right: i64) -> Result<u64, String> {
    let divided = |result: Option<i64>| match right {
        0 => Err("DivideByZeroException".to_owned()),
        _ => result.ok_or_else(overflow),
    };
    let value = match operator {
        Binary::Add => left.checked_add(right).ok_or_else(overflow)?,
        Binary::Subtract => left.checked_sub(right).ok_or_else(overflow)?,
        Binary::Multiply => left.checked_mul(right).ok_or_else(overflow)?,
        Binary::Divide => divided(left.checked_div(right))?,
        Binary::Remainder => divided(Some(left.checked_rem(right).unwrap_or(0)))?,
        Binary::Compare => left.cmp(&right) as i64,
        Binary::BitwiseAnd => left & right,
        Binary::BitwiseOr => left | right,
        Binary::BitwiseXor => left ^ right,
        Binary::ShiftLeft | Binary::ShiftRight => return Err("A shift is not interpreted yet".to_owned()),
        comparison => i64::from(holds(comparison, left, right)),
    };

    Ok(value.cast_unsigned())
}

fn floats(operator: Binary, left: f64, right: f64) -> Result<u64, String> {
    Ok(match operator {
        Binary::Add => (left + right).to_bits(),
        Binary::Subtract => (left - right).to_bits(),
        Binary::Multiply => (left * right).to_bits(),
        Binary::Equal => u64::from(left == right),
        Binary::NotEqual => u64::from(left != right),
        Binary::Less => u64::from(left < right),
        Binary::LessOrEqual => u64::from(left <= right),
        Binary::Greater => u64::from(left > right),
        Binary::GreaterOrEqual => u64::from(left >= right),
        _ => return Err("This operator on `float`s is not interpreted yet".to_owned()),
    })
}
