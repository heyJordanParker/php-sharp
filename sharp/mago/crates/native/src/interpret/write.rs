//! Writes each function of the middle form as the instructions the loop runs.

use std::cell::OnceCell;

use sharp_runtime::compiled;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::names;
use sharp_runtime::statics;
use sharp_runtime::value::Text;

use crate::eval::Runs;
use crate::interpret::By;
use crate::interpret::Code;
use crate::interpret::File;
use crate::interpret::Instruction;
use crate::interpret::NONE;
use crate::interpret::Register;
use crate::interpret::Slot;
use crate::interpret::Written;
use crate::mir::Binary;
use crate::mir::CaseValue;
use crate::mir::Catch;
use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Item;
use crate::mir::Local;
use crate::mir::MixedOperator;
use crate::mir::Part;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::php::operators;

use super::Case;

/// The variables a text passes to what it runs, each by its name and its register.
pub(super) type Scope = Vec<(Text, Register)>;

pub(super) fn program(program: &Program) -> Result<Written, String> {
    let mut texts = Vec::new();
    let mut literals = Vec::new();
    let mut scopes = Vec::new();
    // A class the program compiled may close an object that the text lets go of.
    let destructs = program.functions.iter().any(|held| held.name.to_ascii_lowercase().ends_with(b"::__destruct"))
        || names::any_destructor();
    let functions = program
        .functions
        .iter()
        .map(|function| code(program, function, destructs, &mut texts, &mut literals, &mut scopes));
    let mut functions: Vec<Code> = functions.collect::<Result<_, _>>()?;
    if let Some(main) = functions.get_mut(program.main.0) {
        main.listed.clear();
    }

    let narrow = functions.iter().all(|function| function.words <= super::NARROW);
    let methods = program.classes.iter();
    let methods =
        methods.map(|class| class.methods.iter().map(|held| held.map(|function| function.0 as u32)).collect());

    let cases = program.classes.iter().map(cases).collect();
    let methods = methods.collect();

    Ok(Written {
        functions,
        narrow,
        declared: Vec::new(),
        later: OnceCell::new(),
        methods,
        cases,
        texts,
        literals,
        caught: Vec::new(),
        scopes,
    })
}

/// What each field of each case starts as. A field the case gives no value, as each of a class's statics, starts as zero
/// or null.
fn cases(class: &Class) -> Vec<Case> {
    let case = |values: &Vec<CaseValue>| {
        let field = |(at, kind): (usize, &Type)| match values.get(at) {
            // A value of any type starts as zero where it starts as null.
            Some(CaseValue::Int(0)) if *kind == Type::Mixed => Mixed::Null,
            Some(CaseValue::Int(value)) => Mixed::Int(*value),
            Some(CaseValue::Text(text)) => Mixed::String(Text::new(text.clone())),
            None => match kind {
                Type::Int => Mixed::Int(0),
                Type::Float => Mixed::Float(0.0),
                Type::Bool => Mixed::Bool(false),
                _ => Mixed::Null,
            },
        };

        Case { fields: class.fields.iter().enumerate().map(field).collect(), object: OnceCell::new() }
    };

    class.cases.iter().map(case).collect()
}

/// The register of the values file each of a function's locals is, for one that holds a value of any type.
pub(super) fn registers(function: &Function) -> Result<Vec<Register>, String> {
    Ok(slots(function)?.0.iter().map(|slot| slot.at).collect())
}

fn file(kind: Type) -> Result<File, String> {
    match kind {
        Type::Int | Type::Float | Type::Bool => Ok(File::Word),
        Type::Text | Type::Array | Type::Mixed | Type::Object => Ok(File::Value),
        _ => Err(format!("A value of the type {kind:?} is not interpreted yet")),
    }
}

/// Each local's register: the parameters are the first of each file, where the caller writes them.
fn slots(function: &Function) -> Result<(Vec<Slot>, [Register; 2]), String> {
    let mut next = [0, 0];
    let slots = function
        .locals
        .iter()
        .map(|kind| {
            let file = file(*kind)?;
            let at = next[file as usize];
            next[file as usize] = advance(at, 1)?;

            Ok(Slot { file, at })
        })
        .collect::<Result<_, String>>()?;

    Ok((slots, next))
}

fn advance(register: Register, by: usize) -> Result<Register, String> {
    u16::try_from(by)
        .ok()
        .and_then(|by| register.checked_add(by))
        .filter(|register| *register != NONE)
        .ok_or_else(|| "A function with more registers than the interpreter has".to_owned())
}

/// The place of a parameter, as an instruction holds it.
fn place(at: i64) -> Result<u16, String> {
    u16::try_from(at).map_err(|_| "A function with more parameters than the interpreter has".to_owned())
}

type Within = Vec<(u32, bool)>;
/// A label's name, its place, the `try`s open around it and what else is.
type Label = (Vec<u8>, u32, usize, Within);
/// A `goto`'s jump, the label it names, the `try`s open around it and what else is.
type Goto = (usize, Vec<u8>, usize, Within, Site);

/// The file, by its place among the texts, and the line of a statement.
type Site = (u32, u32);

/// Where an operator that answers two `int`s at once finds one of them.
#[derive(Clone, Copy)]
enum Side {
    Value(Register),
    Word(Register),
    /// A number written in the text.
    Number(i32),
}

/// An operand of such an operator.
#[derive(Clone, Copy)]
struct Operand<'expression> {
    side: Side,
    /// What the operator on any two values reads instead: a variable that may hold nothing, whose read warns, and a
    /// written number, which no register holds yet.
    instead: Option<&'expression Expression>,
}

struct Writer<'program> {
    program: &'program Program,
    texts: &'program mut Vec<Text>,
    literals: &'program mut Vec<Mixed>,
    scopes: &'program mut Vec<Scope>,
    locals: Vec<Slot>,
    instructions: Vec<Instruction>,
    lines: Vec<(u32, u32, u32)>,
    gave: Vec<(u32, u16)>,
    /// The registers that are globals, each with its name.
    globals: Vec<(usize, Register)>,
    /// Whether an object may have a `__destruct`, so a statement lets go of what it held aside as it ends.
    destructs: bool,
    /// The first free register of each file, and the most ever taken.
    next: [Register; 2],
    most: [Register; 2],
    /// The jumps of each open loop's `break`s and `continue`s, which get their place once it is known.
    loops: Vec<(Vec<usize>, Vec<usize>)>,
    /// The open `try`s, each with the `finally` leaving it runs, and how many are open around each loop.
    guards: Vec<Vec<Statement>>,
    around: Vec<usize>,
    /// The open loops and `finally`s, each by the number it took as it opened, and whether it is a `finally`.
    within: Within,
    opened: u32,
    /// Each label's name, its place, and what is open around it.
    labels: Vec<Label>,
    /// The jump of each `goto`, the label it names, and what is open around it.
    gotos: Vec<Goto>,
}

/// Where the instruction jumps to, for one that may. Every instruction that jumps is listed, since the dispatch loop
/// fetches without a check.
fn target(instruction: &mut Instruction) -> Option<&mut u32> {
    match instruction {
        Instruction::Jump { to, .. }
        | Instruction::JumpIfZero { to, .. }
        | Instruction::JumpEqual { to, .. }
        | Instruction::JumpEqualImmediate { to, .. }
        | Instruction::JumpEqualWord { to, .. }
        | Instruction::JumpNotEqual { to, .. }
        | Instruction::JumpNotEqualImmediate { to, .. }
        | Instruction::JumpNotEqualWord { to, .. }
        | Instruction::JumpLess { to, .. }
        | Instruction::JumpLessImmediate { to, .. }
        | Instruction::JumpLessWord { to, .. }
        | Instruction::JumpLessOrEqual { to, .. }
        | Instruction::JumpLessOrEqualImmediate { to, .. }
        | Instruction::JumpLessOrEqualWord { to, .. }
        | Instruction::JumpGreater { to, .. }
        | Instruction::JumpGreaterImmediate { to, .. }
        | Instruction::JumpGreaterWord { to, .. }
        | Instruction::JumpGreaterOrEqual { to, .. }
        | Instruction::JumpGreaterOrEqualImmediate { to, .. }
        | Instruction::JumpGreaterOrEqualWord { to, .. }
        | Instruction::JumpIfNotZero { to, .. }
        | Instruction::JumpUnlessEqual { to, .. }
        | Instruction::JumpUnlessNotEqual { to, .. }
        | Instruction::JumpUnlessLess { to, .. }
        | Instruction::JumpUnlessLessOrEqual { to, .. }
        | Instruction::JumpUnlessEqualImmediate { to, .. }
        | Instruction::JumpUnlessNotEqualImmediate { to, .. }
        | Instruction::JumpUnlessLessImmediate { to, .. }
        | Instruction::JumpUnlessLessOrEqualImmediate { to, .. }
        | Instruction::JumpUnlessGreaterImmediate { to, .. }
        | Instruction::JumpUnlessGreaterOrEqualImmediate { to, .. }
        | Instruction::JumpUnlessFloatLess { to, .. }
        | Instruction::JumpUnlessFloatLessOrEqual { to, .. }
        | Instruction::JumpIfIsset { to, .. }
        | Instruction::Try { to, .. }
        | Instruction::CatchIf { to, .. }
        | Instruction::JumpUnlessIsset { to, .. }
        | Instruction::IncrementSet { to, .. }
        | Instruction::Next { to, .. }
        | Instruction::Spread { done: to, .. }
        | Instruction::LoopIfLess { to, .. }
        | Instruction::LoopIfLessOrEqual { to, .. }
        | Instruction::LoopIfLessImmediate { to, .. }
        | Instruction::LoopIfLessOrEqualImmediate { to, .. }
        | Instruction::Ints { done: to, .. }
        | Instruction::IntsImmediate { done: to, .. }
        | Instruction::IntsWord { done: to, .. }
        | Instruction::WordInts { done: to, .. }
        | Instruction::IntsFrom { done: to, .. }
        | Instruction::AddInts { done: to, .. }
        | Instruction::AddIntsImmediate { done: to, .. }
        | Instruction::AddIntsWord { done: to, .. }
        | Instruction::AddWordInts { done: to, .. }
        | Instruction::AddIntsFrom { done: to, .. }
        | Instruction::SubtractInts { done: to, .. }
        | Instruction::SubtractIntsImmediate { done: to, .. }
        | Instruction::SubtractIntsWord { done: to, .. }
        | Instruction::SubtractWordInts { done: to, .. }
        | Instruction::SubtractIntsFrom { done: to, .. }
        | Instruction::MultiplyInts { done: to, .. }
        | Instruction::MultiplyIntsImmediate { done: to, .. }
        | Instruction::MultiplyIntsWord { done: to, .. }
        | Instruction::MultiplyWordInts { done: to, .. }
        | Instruction::MultiplyIntsFrom { done: to, .. }
        | Instruction::RemainderInts { done: to, .. }
        | Instruction::RemainderIntsImmediate { done: to, .. }
        | Instruction::RemainderIntsWord { done: to, .. }
        | Instruction::RemainderWordInts { done: to, .. }
        | Instruction::RemainderIntsFrom { done: to, .. } => Some(to),
        _ => None,
    }
}

/// Proves what the dispatch loop takes for granted: no jump leaves the function, and its last instruction returns.
fn check_targets(instructions: &mut [Instruction]) -> Result<(), String> {
    let count = instructions.len();
    let leaves = instructions.iter_mut().any(|one| target(one).is_some_and(|to| *to as usize >= count));
    if leaves || !matches!(instructions.last(), Some(Instruction::Return { .. })) {
        return Err("A function whose jumps leave it".to_owned());
    }

    Ok(())
}

fn code(
    program: &Program,
    function: &Function,
    destructs: bool,
    texts: &mut Vec<Text>,
    literals: &mut Vec<Mixed>,
    scopes: &mut Vec<Scope>,
) -> Result<Code, String> {
    let (locals, next) = slots(function)?;
    let mut writer = Writer {
        program,
        texts,
        literals,
        scopes,
        locals,
        destructs,
        instructions: Vec::new(),
        lines: Vec::new(),
        gave: Vec::new(),
        globals: Vec::new(),
        next,
        most: next,
        loops: Vec::new(),
        guards: Vec::new(),
        around: Vec::new(),
        within: Vec::new(),
        opened: 0,
        labels: Vec::new(),
        gotos: Vec::new(),
    };
    writer.statements(&function.body)?;
    writer.go_to()?;
    // A `void` function's last statement is no `return`.
    let nothing = writer.take(File::Word)?;
    writer.instructions.push(Instruction::Constant { to: nothing, word: 0 });
    writer.leave_globals(None);
    writer.instructions.push(Instruction::Return { value: nothing });

    let parameters = writer.locals.iter().copied().zip(function.locals.iter().copied()).take(function.parameters);
    let parameters = parameters.collect();
    let values = usize::from(writer.most[File::Value as usize]);

    let at = function.name.windows(2).position(|pair| pair == b"::");
    let class = at.map_or_else(Vec::new, |at| function.name[..at].to_vec());

    let words = usize::from(writer.most[File::Word as usize]);
    let mut instructions = writer.instructions;
    check_targets(&mut instructions)?;
    let generator =
        instructions.iter().any(|one| matches!(one, Instruction::Yield { .. } | Instruction::YieldFrom { .. }));

    let shown = function.body.iter().find_map(|statement| match statement {
        Statement::Shown(name) => Some(name),
        _ => None,
    });
    let listed = shown.unwrap_or(&function.name).clone();
    let instance = function.body.iter().any(|statement| matches!(statement, Statement::Instance));

    Ok(Code {
        listed,
        instance,
        class,
        instructions,
        lines: writer.lines,
        gave: writer.gave,
        globals: writer.globals,
        parameters,
        returns: function.returns,
        values,
        words,
        generator,
    })
}

/// Whether working the expression out writes a local.
fn writes(expression: &Expression) -> bool {
    match expression {
        Expression::Int(_)
        | Expression::Float(_)
        | Expression::Bool(_)
        | Expression::Text(_)
        | Expression::Local(_)
        | Expression::Runtime("sharp_defined" | "sharp_variable", ..) => false,
        Expression::Unary(_, value)
        | Expression::Boxed(_, value)
        | Expression::IntToFloat(value)
        | Expression::At(_, value)
        | Expression::Called(_, value)
        | Expression::Gave(_, value) => writes(value),
        Expression::Binary(_, _, left, right) | Expression::And(left, right) | Expression::Or(left, right) => {
            writes(left) || writes(right)
        }
        Expression::Call(_, arguments) => arguments.iter().any(writes),
        // Arithmetic on two values runs no code of the text's.
        Expression::Mixed(operator, left, right) if *operator as u8 <= MixedOperator::Remainder as u8 => {
            writes(left) || writes(right)
        }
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

/// The constant an immediate operand holds.
/// The value of an expression that is the same each time it runs.
fn literal(expression: &Expression) -> Option<Mixed> {
    match expression {
        Expression::Int(value) => Some(Mixed::Int(*value)),
        Expression::Float(value) => Some(Mixed::Float(*value)),
        Expression::Bool(value) => Some(Mixed::Bool(*value)),
        Expression::Text(text) => Some(Mixed::String(Text::new(text.clone()))),
        Expression::Null(Type::Mixed) => Some(Mixed::Null),
        Expression::ArrayOf(items) => literal_array(items),
        Expression::Boxed(_, inner)
        | Expression::At(_, inner)
        | Expression::Called(_, inner)
        | Expression::Gave(_, inner) => literal(inner),
        _ => None,
    }
}

/// The array of the items, where each is a literal under a literal `int` or `string` key, or none.
fn literal_array(items: &[Item]) -> Option<Mixed> {
    let mut array = Array::new();
    for item in items {
        match item {
            Item::Next(value) => array.push(literal(value)?),
            Item::At(key, value) => {
                let key = literal(key)?;
                if !matches!(key, Mixed::Int(_) | Mixed::String(_)) {
                    return None;
                }
                array.insert(compiled::key(&key), literal(value)?);
            }
            Item::Spread(_) => return None,
        }
    }

    Some(Mixed::Array(array))
}

fn immediate(expression: &Expression) -> Option<i32> {
    match expression {
        Expression::Int(value) => i32::try_from(*value).ok(),
        Expression::At(_, inner) | Expression::Called(_, inner) | Expression::Gave(_, inner) => immediate(inner),
        _ => None,
    }
}

/// Whether the condition is one comparison.
fn compares(condition: &Expression) -> bool {
    match condition {
        Expression::At(_, inner) | Expression::Called(_, inner) | Expression::Gave(_, inner) => compares(inner),
        Expression::Binary(operator, Type::Int | Type::Bool, ..) => is_comparison(*operator),
        _ => false,
    }
}

/// The jump back to `top` that does what a loop's one test and the jump after it do.
fn looping(test: &Instruction, top: u32) -> Option<Instruction> {
    Some(match *test {
        Instruction::JumpUnlessLess { left, right, .. } => Instruction::LoopIfLess { left, right, to: top },
        Instruction::JumpUnlessLessOrEqual { left, right, .. } => {
            Instruction::LoopIfLessOrEqual { left, right, to: top }
        }
        Instruction::JumpUnlessLessImmediate { left, right, .. } => {
            Instruction::LoopIfLessImmediate { left, right, to: top }
        }
        Instruction::JumpUnlessLessOrEqualImmediate { left, right, .. } => {
            Instruction::LoopIfLessOrEqualImmediate { left, right, to: top }
        }
        _ => return None,
    })
}

/// The expression under the sites that say where it is written.
fn beneath(expression: &Expression) -> &Expression {
    match expression {
        Expression::At(_, inner) | Expression::Called(_, inner) | Expression::Gave(_, inner) => beneath(inner),
        _ => expression,
    }
}

impl Writer<'_> {
    fn take(&mut self, file: File) -> Result<Register, String> {
        self.reserve(file, 1)
    }

    /// Takes `count` registers in a row, and gives the first.
    fn reserve(&mut self, file: File, count: usize) -> Result<Register, String> {
        let file = file as usize;
        let first = self.next[file];
        self.next[file] = advance(first, count)?;
        self.most[file] = self.most[file].max(self.next[file]);

        Ok(first)
    }

    /// `eval`, `include` or `require` in a text: what it runs, whether once or the file an `eval` is written in, then
    /// each variable's name and local.
    fn run_text(&mut self, symbol: &str, arguments: &[Expression], to: Register) -> Result<(), String> {
        let [code, second, held @ ..] = arguments else {
            return Err("A text to run with nothing to run".to_owned());
        };
        let code = self.operand(code)?;
        let runs = match symbol {
            "sharp_eval" => Runs::Eval,
            "sharp_include" => Runs::Include,
            _ => Runs::Require,
        };
        let (once, file) = match second {
            Expression::Bool(once) => (*once, self.text(b"")),
            Expression::Text(file) => (false, self.text(file)),
            _ => return Err("A text to run from no place".to_owned()),
        };
        let scope = self.scope(held)?;
        self.instructions.push(Instruction::Run { to, runs, code, once, file, scope });

        Ok(())
    }

    /// The text's variables, each written as its name and its local.
    fn scope(&mut self, held: &[Expression]) -> Result<u32, String> {
        let mut scope = Vec::with_capacity(held.len() / 2);
        for pair in held.chunks(2) {
            let [Expression::Text(name), Expression::Local(local)] = pair else {
                return Err("A variable with no name or no local".to_owned());
            };
            scope.push((Text::new(name.clone()), self.local(*local)?.at));
        }
        self.scopes.push(scope);

        Ok((self.scopes.len() - 1) as u32)
    }

    fn local(&self, local: Local) -> Result<Slot, String> {
        self.locals.get(local.0).copied().ok_or_else(|| "A local the function does not have".to_owned())
    }

    /// Writes the instruction on the array the place holds. A property's array is taken out of it for the write, which
    /// then changes it where it lies, and put back.
    fn in_place(&mut self, place: &Place, write: impl FnOnce(Register) -> Instruction) -> Result<(), String> {
        match place {
            Place::Local(array) => {
                let array = self.local(*array)?.at;
                self.instructions.push(write(array));
            }
            Place::Field(object, class, at) => {
                if file(self.field(*class, *at)?)? != File::Value {
                    return Err("A write into a property that holds no array".to_owned());
                }
                let object = self.operand(object)?;
                let field = advance(0, *at)?;
                let array = self.take(File::Value)?;
                self.instructions.push(Instruction::TakeField { to: array, object, at: field });
                self.instructions.push(write(array));
                self.instructions.push(Instruction::PutField { object, at: field, from: array });
            }
            Place::Element(..) => return Err("A write into a list of lists is not interpreted yet".to_owned()),
        }

        Ok(())
    }

    /// Puts the entries of the spread value at the end of the array.
    fn spread(&mut self, array: Register, values: &Expression) -> Result<(), String> {
        // The walk replaces what it walks with its iterator, so it takes a register of its own.
        let walked = self.take(File::Value)?;
        self.write_to(values, Slot { file: File::Value, at: walked })?;
        let spread = self.jump(Instruction::Spread { array, values: walked, done: 0 });
        let position = self.take(File::Word)?;
        self.instructions.push(Instruction::Constant { to: position, word: 0 });
        let (key, value) = (self.take(File::Value)?, self.take(File::Value)?);
        let top = self.here();
        let next = Instruction::Next { array: walked, position, key, value, site: u32::MAX, to: 0 };
        let done = self.jump(next);
        self.instructions.push(Instruction::SpreadEntry { array, key, value });
        self.instructions.push(Instruction::Jump { to: top });
        self.land(&[spread, done], self.here());

        Ok(())
    }

    /// The register of the values file that holds a part of a call on a shared value.
    fn shared_part(&mut self, part: Option<&Expression>) -> Result<Register, String> {
        let at = self.take(File::Value)?;
        self.write_to(part.ok_or("A shared value's call of no value")?, Slot { file: File::Value, at })?;

        Ok(at)
    }

    /// The file the expression's value goes in.
    fn file_of(&self, expression: &Expression) -> Result<File, String> {
        Ok(match expression {
            Expression::Text(_)
            | Expression::Join(_)
            | Expression::IntToText(_)
            | Expression::ArrayOf(_)
            | Expression::ArrayGet(..)
            | Expression::Boxed(..)
            | Expression::Mixed(..)
            | Expression::Checked(..)
            | Expression::Instance(..)
            | Expression::Binary(_, Type::Mixed, ..)
            | Expression::Case(..)
            | Expression::Statics(_)
            | Expression::Given(
                "sharp_eval" | "sharp_include" | "sharp_require" | "sharp_variables" | "sharp_compact",
                ..,
            )
            | Expression::Runtime(
                "sharp_call_function"
                | "sharp_call_static"
                | "sharp_new"
                | "sharp_call_scoped"
                | "sharp_class_name"
                | "sharp_look"
                | "sharp_unhandled_match"
                | "sharp_clone"
                | "sharp_call_computed"
                | "sharp_static_found"
                | "sharp_static_keep"
                | "sharp_property"
                | "sharp_property_set"
                | "sharp_property_isset"
                | "sharp_property_unset"
                | "sharp_to_array"
                | "sharp_to_object"
                | "sharp_std_class_new"
                | "sharp_declare"
                | "sharp_bind_class"
                | "sharp_unpack"
                | "sharp_iterable"
                | "sharp_unreferenced"
                | "sharp_yielded"
                | "sharp_unset_path"
                | "sharp_sited"
                | "sharp_exit"
                | "sharp_arm"
                | "sharp_silence"
                | "sharp_unsilence"
                | "sharp_call_value"
                | "sharp_call_spread"
                | "sharp_new_spread"
                | "sharp_property_share"
                | "sharp_spread"
                | "sharp_new_of"
                | "sharp_arguments_take"
                | "sharp_arguments_all"
                | "sharp_arguments_at"
                | "sharp_yield"
                | "sharp_yield_from"
                | "sharp_trace"
                | "sharp_trace_text"
                | "sharp_spread_get"
                | operators::NOT,
                ..,
            )
            | Expression::Named(..)
            | Expression::Runtime(
                "sharp_unset" | "sharp_unwritten" | "sharp_defined" | "sharp_variable" | "sharp_shared_new"
                | "sharp_shared_of" | "sharp_shared_get",
                ..,
            )
            | Expression::Mutate(
                "sharp_array_share" | "sharp_mixed_share" | "sharp_array_unset" | "sharp_offset_unset",
                ..,
            )
            | Expression::New(..)
            | Expression::Allocate(_)
            | Expression::Initialize(..) => File::Value,
            Expression::Field(_, class, at) | Expression::SetField(_, class, at, _) => file(self.field(*class, *at)?)?,
            Expression::Invoke(_, returns, _) => returns.map_or(Ok(File::Word), file)?,
            Expression::Null(kind) => file(*kind)?,
            Expression::Local(local) | Expression::Assign(local, _) | Expression::Replace(local, _) => {
                self.local(*local)?.file
            }
            Expression::Then(_, value)
            | Expression::At(_, value)
            | Expression::Called(_, value)
            | Expression::Gave(_, value)
            | Expression::Around(_, value, _) => self.file_of(value)?,
            Expression::Conditional(_, then, _) => self.file_of(then)?,
            Expression::Cast(kind, _) | Expression::Unboxed(kind, _) => file(*kind)?,
            Expression::Call(function, _) => {
                let callee = self.program.functions.get(function.0).ok_or("A call of no function")?;
                callee.returns.map_or(Ok(File::Word), file)?
            }
            _ => File::Word,
        })
    }

    fn field(&self, class: ClassId, at: usize) -> Result<Type, String> {
        let class = self.program.classes.get(class.0).ok_or("A class the program does not have")?;

        class.fields.get(at).copied().ok_or_else(|| "A field the class does not have".to_owned())
    }

    /// Writes an instruction that runs other code, which finds the globals in their table.
    fn call_out(&mut self, mut instruction: Instruction) -> Result<(), String> {
        if self.globals.is_empty() {
            self.instructions.push(instruction);
            return Ok(());
        }
        // A result that goes into a global waits in a register of its own, or the `Load` would undo it.
        let result = match &mut instruction {
            Instruction::CallNamed { to, .. } => Some(to),
            Instruction::Call { to, .. } | Instruction::Invoke { to, .. } if to.file == File::Value => Some(&mut to.at),
            _ => None,
        };
        let held = match result.filter(|to| self.globals.iter().any(|(_, register)| register == *to)) {
            Some(result) => {
                let held = self.take(File::Value)?;
                Some((std::mem::replace(result, held), held))
            }
            None => None,
        };
        self.instructions.push(Instruction::Publish { kept: NONE, leaving: false });
        self.instructions.push(instruction);
        self.instructions.push(Instruction::Load);
        if let Some((to, from)) = held {
            self.instructions.push(Instruction::CopyValue { to, from });
        }

        Ok(())
    }

    /// Gives the globals back before the function returns the value `kept`, which stays in its register.
    fn leave_globals_for_now(&mut self) {
        if !self.globals.is_empty() {
            self.instructions.push(Instruction::Publish { kept: NONE, leaving: false });
        }
    }

    fn leave_globals(&mut self, kept: Option<Register>) {
        if !self.globals.is_empty() {
            self.instructions.push(Instruction::Publish { kept: kept.unwrap_or(NONE), leaving: true });
        }
    }

    fn call_named<'call>(
        &mut self,
        named: impl Iterator<Item = &'call Expression>,
        by: By,
        arguments: &[Expression],
        to: Register,
    ) -> Result<(), String> {
        let name = self.texts.len() as u32;
        for part in named {
            let Expression::Text(text) = part else {
                return Err("A call of a computed name".to_owned());
            };
            self.text(text);
        }
        let first = self.reserve(File::Value, arguments.len())?;
        for (at, argument) in (first..).zip(arguments) {
            self.write_to(argument, Slot { file: File::Value, at })?;
        }
        let count = advance(0, arguments.len())?;
        self.call_out(Instruction::CallNamed { to, name, by, first, count })?;

        Ok(())
    }

    /// A call of the runtime on the arguments a function is given, whose ints and bools it takes boxed.
    fn asked(&mut self, symbol: &str, passed: &[Expression], to: Register) -> Result<(), String> {
        let (by, kinds, result): (By, &[Type], Type) = match symbol {
            "sharp_arguments_give" => (By::GiveArguments, &[Type::Int, Type::Array], Type::Bool),
            "sharp_arguments_give_named" => (By::GiveNamedArguments, &[Type::Int], Type::Bool),
            "sharp_arguments_give_spread" => {
                (By::GiveSpreadArguments, &[Type::Array, Type::Mixed, Type::Int, Type::Bool], Type::Bool)
            }
            "sharp_arguments_take" => (By::TakeArguments, &[Type::Int], Type::Array),
            "sharp_arguments_count" => (By::CountArguments, &[Type::Array], Type::Int),
            "sharp_arguments_all" => (By::AllArguments, &[Type::Array, Type::Array], Type::Array),
            _ => (By::ArgumentAt, &[Type::Array, Type::Array, Type::Int], Type::Mixed),
        };
        let boxed: Vec<Expression> = passed
            .iter()
            .zip(kinds)
            .map(|(value, &kind)| match kind {
                Type::Int | Type::Bool => Expression::Boxed(kind, Box::new(value.clone())),
                _ => value.clone(),
            })
            .collect();
        match result {
            Type::Int | Type::Bool => {
                let held = self.take(File::Value)?;
                self.call_named(std::iter::empty(), by, &boxed, held)?;
                self.instructions.push(match result {
                    Type::Int => Instruction::CastInt { to, from: held },
                    _ => Instruction::CastBool { to, from: held },
                });

                Ok(())
            }
            _ => self.call_named(std::iter::empty(), by, &boxed, to),
        }
    }

    fn allocate(&mut self, class: ClassId, to: Register) -> Result<(), String> {
        let fields = self.program.classes.get(class.0).ok_or("A class the program does not have")?.fields.len();
        let fields = advance(0, fields)?;
        self.instructions.push(Instruction::New { to, class: class.0 as u32, fields });

        Ok(())
    }

    /// Writes the value to the object's field, which holds it as a value of any type.
    fn set_field(&mut self, object: Register, class: ClassId, at: usize, value: &Expression) -> Result<(), String> {
        if matches!(value, Expression::Runtime("sharp_unwritten", ..)) {
            self.instructions.push(Instruction::Unwrite { object, at: advance(0, at)? });

            return Ok(());
        }
        let kind = self.field(class, at)?;
        let from = self.operand(value)?;
        let from = match kind {
            Type::Int | Type::Float | Type::Bool => {
                let held = self.take(File::Value)?;
                self.instructions.push(match kind {
                    Type::Bool => Instruction::BoxBool { to: held, from },
                    Type::Float => Instruction::BoxFloat { to: held, from },
                    _ => Instruction::Box { to: held, from },
                });
                held
            }
            _ => from,
        };
        self.instructions.push(Instruction::SetField { object, at: advance(0, at)?, from });

        Ok(())
    }

    fn get_field(&mut self, object: Register, class: ClassId, at: usize, to: Register) -> Result<(), String> {
        let kind = self.field(class, at)?;
        let at = advance(0, at)?;
        if file(kind)? == File::Value {
            self.instructions.push(Instruction::Field { to, object, at });

            return Ok(());
        }
        let held = self.take(File::Value)?;
        self.instructions.push(Instruction::Field { to: held, object, at });
        self.instructions.push(match kind {
            Type::Bool => Instruction::CastBool { to, from: held },
            Type::Float => Instruction::CastFloat { to, from: held },
            _ => Instruction::CastInt { to, from: held },
        });

        Ok(())
    }

    /// Writes the arguments to the registers past every one taken, which become the callee's first, in the order of
    /// their files, as its parameters are.
    fn arguments(&mut self, arguments: &[(File, &Expression)]) -> Result<[Register; 2], String> {
        let count = |file| arguments.iter().filter(|argument| argument.0 == file).count();
        let words = self.reserve(File::Word, count(File::Word))?;
        let values = self.reserve(File::Value, count(File::Value))?;
        let mut next = [words, values];
        for (file, argument) in arguments {
            let at = next[*file as usize];
            next[*file as usize] = advance(at, 1)?;
            self.write_to(argument, Slot { file: *file, at })?;
        }

        Ok([words, values])
    }

    fn here(&self) -> u32 {
        self.instructions.len() as u32
    }

    /// Gives each jump at `jumps` its place.
    fn land(&mut self, jumps: &[usize], place: u32) {
        for &jump in jumps {
            if let Some(to) = self.instructions.get_mut(jump).and_then(target) {
                *to = place;
            }
        }
    }

    /// Gives each `goto` the place of its label.
    fn go_to(&mut self) -> Result<(), String> {
        for (jump, name, open, within, site) in std::mem::take(&mut self.gotos) {
            let Some((_, place, held, around)) = self.labels.iter().find(|label| label.0 == name) else {
                let why = format!("'goto' to undefined label '{}'", String::from_utf8_lossy(&name));

                return Err(self.fatal(&why, site));
            };
            let place = *place;
            if !within.starts_with(around) {
                return Err(self.fatal("'goto' into loop or switch statement is disallowed", site));
            }
            if within.iter().skip(around.len()).any(|&(_, finally)| finally) {
                return Err(self.fatal("jumping out of a finally block is disallowed", site));
            }
            if *held != open {
                return Err("A `goto` into or out of a `try` is not interpreted yet".to_owned());
            }
            self.land(&[jump], place);
        }

        Ok(())
    }

    fn jump(&mut self, instruction: Instruction) -> usize {
        self.instructions.push(instruction);

        self.instructions.len() - 1
    }

    /// Closes each open `try` past the first `kept`, running its `finally`, on the way out of them.
    fn leave(&mut self, kept: usize) -> Result<(), String> {
        let open = self.guards.clone();
        for place in (kept..open.len()).rev() {
            self.instructions.push(Instruction::EndTry);
            self.guards.truncate(place);
            let finally = open.get(place).ok_or("A `try` that is not open")?;
            self.finally(finally)?;
        }
        self.guards = open;

        Ok(())
    }

    fn finally(&mut self, statements: &[Statement]) -> Result<(), String> {
        self.opened += 1;
        self.within.push((self.opened, true));
        self.statements(statements)?;
        self.within.pop();

        Ok(())
    }

    /// Writes what dropping a generator at the `yield` of the instruction `yielded` runs: each open `finally`, as a
    /// `return` there does.
    fn closed(&mut self, yielded: usize, to: Register) -> Result<(), String> {
        if self.guards.iter().all(Vec::is_empty) {
            return Ok(());
        }
        let over = self.jump(Instruction::Jump { to: 0 });
        let here = self.here();
        if let Some(Instruction::Yield { dropped, .. } | Instruction::YieldFrom { dropped, .. }) =
            self.instructions.get_mut(yielded)
        {
            *dropped = here;
        }
        self.leave(0)?;
        self.instructions.push(Instruction::ReturnValue { value: to });
        self.land(&[over], self.here());

        Ok(())
    }

    fn attempt(&mut self, body: &[Statement], catches: &[Catch], finally: &[Statement]) -> Result<(), String> {
        // A `finally` is a `try` around the rest, which runs it on each way out.
        let around = if finally.is_empty() {
            None
        } else {
            let exception = self.take(File::Value)?;
            let thrown = self.jump(Instruction::Try { exception, to: 0 });
            self.guards.push(finally.to_vec());
            Some((exception, thrown))
        };
        if catches.is_empty() {
            self.statements(body)?;
        } else {
            let exception = self.take(File::Value)?;
            let thrown = self.jump(Instruction::Try { exception, to: 0 });
            self.guards.push(Vec::new());
            self.statements(body)?;
            self.guards.pop();
            self.instructions.push(Instruction::EndTry);
            let mut done = vec![self.jump(Instruction::Jump { to: 0 })];
            self.land(&[thrown], self.here());
            for catch in catches {
                let mut taken = Vec::new();
                for &class in &catch.types {
                    let name = u32::try_from(class).map_err(|_| "A `catch` of no class")?;
                    taken.push(self.jump(Instruction::CatchIf { exception, name, to: 0 }));
                }
                // A `catch` of `Throwable` names no class, and takes every exception.
                let next = (!taken.is_empty()).then(|| self.jump(Instruction::Jump { to: 0 }));
                self.land(&taken, self.here());
                if let Some(local) = catch.local {
                    let into = self.local(local)?;
                    self.copy(into, exception);
                }
                self.statements(&catch.body)?;
                done.push(self.jump(Instruction::Jump { to: 0 }));
                if let Some(next) = next {
                    self.land(&[next], self.here());
                }
            }
            self.instructions.push(Instruction::Throw { from: exception });
            self.land(&done, self.here());
        }
        if let Some((exception, thrown)) = around {
            self.guards.pop();
            self.instructions.push(Instruction::EndTry);
            self.finally(finally)?;
            let done = self.jump(Instruction::Jump { to: 0 });
            self.land(&[thrown], self.here());
            self.finally(finally)?;
            self.instructions.push(Instruction::Throw { from: exception });
            self.land(&[done], self.here());
        }

        Ok(())
    }

    fn statements(&mut self, statements: &[Statement]) -> Result<(), String> {
        for statement in statements {
            let mark = self.next;
            if self.destructs && matches!(statement, Statement::Evaluate(_) | Statement::Set(..)) {
                self.let_go_after(statement)?;
            } else {
                self.statement(statement)?;
            }
            if self.destructs {
                self.instructions.push(Instruction::Pending);
            }
            self.next = mark;
        }

        Ok(())
    }

    /// Writes the statement, then empties each register it held a value aside in, so an object nothing else holds runs
    /// its `__destruct` there. The method finds each global in its table, so the value a global had before is let go
    /// once the frame has given its globals back.
    fn let_go_after(&mut self, statement: &Statement) -> Result<(), String> {
        let (values, mark, most) = (File::Value as usize, self.next[File::Value as usize], self.most);
        self.most[values] = mark;
        if let Statement::Set(local, _) = statement {
            let written = self.local(*local)?;
            if written.file == File::Value && self.globals.iter().any(|(_, register)| *register == written.at) {
                let held = self.take(File::Value)?;
                self.instructions.push(Instruction::CopyValue { to: held, from: written.at });
            }
        }
        self.statement(statement)?;
        self.leave_globals_for_now();
        for at in mark..self.most[values] {
            self.write_to(&Expression::Null(Type::Mixed), Slot { file: File::Value, at })?;
        }
        if !self.globals.is_empty() {
            self.instructions.push(Instruction::Load);
        }
        self.most[values] = self.most[values].max(most[values]);

        Ok(())
    }

    fn statement(&mut self, statement: &Statement) -> Result<(), String> {
        match statement {
            Statement::Global(names) => {
                for (name, local) in names {
                    let held = self.local(*local)?;
                    if held.file != File::Value {
                        return Err("A global that is not a value".to_owned());
                    }
                    self.globals.push((statics::place(name), held.at));
                }
                // Before the first of them the frame has none, as at its start.
                self.instructions.push(Instruction::Load);
            }
            Statement::Instance
            | Statement::Shown(_)
            | Statement::Inline(_)
            | Statement::Frame(..)
            | Statement::Reframe(_) => {}
            Statement::Label(name) => {
                if self.labels.iter().any(|label| label.0 == *name) {
                    let why = format!("Label '{}' already defined", String::from_utf8_lossy(name));

                    return Err(self.fatal(&why, self.site()));
                }
                self.labels.push((name.clone(), self.here(), self.guards.len(), self.within.clone()));
            }
            Statement::Goto(name) => {
                let jump = self.jump(Instruction::Jump { to: 0 });
                self.gotos.push((jump, name.clone(), self.guards.len(), self.within.clone(), self.site()));
            }
            Statement::Line(site) => {
                let file = self.text(site.file.as_bytes());
                self.lines.push((self.instructions.len() as u32, file, site.line));
            }
            Statement::Set(local, value) => {
                let to = self.local(*local)?;
                self.write_to(value, to)?;
            }
            Statement::Evaluate(Expression::Given("sharp_echo", _, arguments)) => {
                let [text] = arguments.as_slice() else {
                    return Err("An echo of no one text".to_owned());
                };
                let from = self.operand(text)?;
                self.instructions.push(Instruction::Echo { from });
            }
            Statement::Evaluate(value) => {
                let file = self.file_of(value)?;
                let at = self.take(file)?;
                self.write_to(value, Slot { file, at })?;
            }
            Statement::Write(parts) | Statement::WriteLine(parts) => {
                // Each value is worked out before the line starts, so a throw writes no half line.
                let mut line = Vec::with_capacity(parts.len() + 1);
                for part in parts {
                    line.push(match part {
                        Part::Text(text) => Instruction::Line { text: self.text(text) },
                        Part::Int(value) => Instruction::LineInt { from: self.operand(value)? },
                        Part::Value(value) => Instruction::LineValue { from: self.operand(value)? },
                    });
                }
                self.instructions.extend(line);
                self.instructions.push(Instruction::EndLine { breaks: matches!(statement, Statement::WriteLine(_)) });
            }
            Statement::If { condition, then, otherwise } if counted(condition, otherwise).is_some() => {
                let Some((array, key)) = counted(condition, otherwise) else {
                    return Err("A count that is none".to_owned());
                };
                let array = self.local(array)?.at;
                let key = self.local(key)?.at;
                // The line of the increment is the one `IncrementSet` names.
                for line in otherwise.iter().filter(|statement| matches!(statement, Statement::Line(_))) {
                    self.statement(line)?;
                }
                let done = self.jump(Instruction::IncrementSet { array, key, to: 0 });
                self.statements(then)?;
                self.land(&[done], self.here());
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
                // The test follows the body, so a turn takes one jump.
                let enter = test_first.then(|| self.jump(Instruction::Jump { to: 0 }));
                let top = self.here();
                self.loops.push((Vec::new(), Vec::new()));
                self.around.push(self.guards.len());
                self.opened += 1;
                self.within.push((self.opened, false));
                self.statements(body)?;
                let (breaks, continues) = self.loops.pop().unwrap_or_default();
                self.around.pop();
                self.within.pop();
                self.land(&continues, self.here());
                self.statements(step)?;
                if let Some(enter) = enter {
                    self.land(&[enter], self.here());
                }
                let mut out = Vec::new();
                let test = self.instructions.len();
                self.unless(condition, &mut out)?;
                let back = self.here();
                // One comparison jumps back itself. A condition of more than one has jumps to the instruction after it.
                let last = self.instructions.len().saturating_sub(1);
                if compares(condition)
                    && out == [last]
                    && let Some(turn) = self.instructions.get(last).and_then(|jump| looping(jump, top))
                {
                    self.instructions.truncate(last);
                    self.instructions.push(turn);
                    out.clear();
                } else {
                    self.instructions.push(Instruction::Jump { to: top });
                }
                // Two `int`s that pass the test go back at once.
                for instruction in self.instructions.iter_mut().skip(test) {
                    if let Instruction::JumpEqual { yes, .. }
                    | Instruction::JumpEqualImmediate { yes, .. }
                    | Instruction::JumpEqualWord { yes, .. }
                    | Instruction::JumpNotEqual { yes, .. }
                    | Instruction::JumpNotEqualImmediate { yes, .. }
                    | Instruction::JumpNotEqualWord { yes, .. }
                    | Instruction::JumpLess { yes, .. }
                    | Instruction::JumpLessImmediate { yes, .. }
                    | Instruction::JumpLessWord { yes, .. }
                    | Instruction::JumpLessOrEqual { yes, .. }
                    | Instruction::JumpLessOrEqualImmediate { yes, .. }
                    | Instruction::JumpLessOrEqualWord { yes, .. }
                    | Instruction::JumpGreater { yes, .. }
                    | Instruction::JumpGreaterImmediate { yes, .. }
                    | Instruction::JumpGreaterWord { yes, .. }
                    | Instruction::JumpGreaterOrEqual { yes, .. }
                    | Instruction::JumpGreaterOrEqualImmediate { yes, .. }
                    | Instruction::JumpGreaterOrEqualWord { yes, .. } = instruction
                        && *yes == back
                    {
                        *yes = top;
                    }
                }
                out.extend(breaks);
                self.land(&out, self.here());
            }
            Statement::ForEach { array, site, key, value, body } => {
                let site = match site {
                    Some((file, line)) => {
                        let at = self.text(file);
                        self.text(line.to_string().as_bytes());
                        at
                    }
                    None => u32::MAX,
                };
                let array = self.local(*array)?.at;
                let key = match key {
                    Some(key) => self.local(*key)?.at,
                    None => NONE,
                };
                let value = self.local(*value)?.at;
                let position = self.take(File::Word)?;
                self.instructions.push(Instruction::Constant { to: position, word: 0 });
                let top = self.here();
                let done = self.jump(Instruction::Next { array, position, key, value, site, to: 0 });
                self.loops.push((Vec::new(), Vec::new()));
                self.around.push(self.guards.len());
                self.opened += 1;
                self.within.push((self.opened, false));
                self.statements(body)?;
                let (mut out, continues) = self.loops.pop().unwrap_or_default();
                self.around.pop();
                self.within.pop();
                self.land(&continues, self.here());
                self.instructions.push(Instruction::Jump { to: top });
                out.push(done);
                self.land(&out, self.here());
            }
            Statement::Break(out) | Statement::Continue(out) => {
                let Some(at) = self.loops.len().checked_sub(out + 1) else {
                    let word = if matches!(statement, Statement::Break(_)) { "break" } else { "continue" };
                    let why = if self.loops.is_empty() {
                        format!("'{word}' not in the 'loop' or 'switch' context")
                    } else {
                        format!("Cannot '{word}' {} levels", out + 1)
                    };

                    return Err(self.fatal(&why, self.site()));
                };
                self.leave(self.around.get(at).copied().unwrap_or_default())?;
                let jump = self.jump(Instruction::Jump { to: 0 });
                let (breaks, continues) = &mut self.loops[at];
                if matches!(statement, Statement::Break(_)) { breaks } else { continues }.push(jump);
            }
            Statement::Throw(value) => {
                let mark = self.next;
                let from = self.take(File::Value)?;
                self.write_to(value, Slot { file: File::Value, at: from })?;
                self.instructions.push(Instruction::Throw { from });
                self.next = mark;
            }
            Statement::Return(Some(value)) => {
                let file = self.file_of(value)?;
                let value = if self.guards.is_empty() {
                    self.operand(value)?
                } else {
                    // A `finally` may set what the value was read from.
                    let at = self.take(file)?;
                    self.write_to(value, Slot { file, at })?;
                    self.leave(0)?;
                    at
                };
                self.leave_globals((file == File::Value).then_some(value));
                self.instructions.push(match file {
                    File::Word => Instruction::Return { value },
                    File::Value => Instruction::ReturnValue { value },
                });
            }
            Statement::Return(None) => {
                self.leave(0)?;
                let value = self.take(File::Word)?;
                self.instructions.push(Instruction::Constant { to: value, word: 0 });
                self.leave_globals(None);
                self.instructions.push(Instruction::Return { value });
            }
            Statement::Try { body, catches, finally } => self.attempt(body, catches, finally)?,
            // Only a compiled exception object holds a message of its own, apart from its property.
            Statement::Message(..) => {}
            Statement::ArraySet(place, key, value) => {
                let key = self.first_operand(key, value)?;
                let value = self.operand(value)?;
                self.in_place(place, |array| Instruction::Insert { array, key, value })?;
            }
            Statement::ArrayPush(place, value) => {
                let value = self.operand(value)?;
                self.in_place(place, |array| Instruction::Push { array, value })?;
            }
            Statement::ArrayIncrement(place, key) => {
                let key = self.operand(key)?;
                self.in_place(place, |array| Instruction::Increment { array, key })?;
            }
            _ => return Err(format!("This statement is not interpreted yet: {statement:?}")),
        }

        Ok(())
    }

    /// The file and line of the statement being written.
    fn site(&self) -> Site {
        self.lines.last().map_or((u32::MAX, 0), |&(_, file, line)| (file, line))
    }

    /// The `Fatal error` PHP ends the run with where a statement compiles to nothing.
    fn fatal(&self, why: &str, (file, line): Site) -> String {
        let file = self.texts.get(file as usize).map_or(&[][..], |file| &**file);

        format!("Fatal error: {why} in {} on line {line}", String::from_utf8_lossy(file))
    }

    fn text(&mut self, text: &[u8]) -> u32 {
        self.texts.push(Text::new(text.to_vec()));

        (self.texts.len() - 1) as u32
    }

    /// Writes the jumps taken when the condition does not hold, and adds them to `no`.
    fn unless(&mut self, condition: &Expression, no: &mut Vec<usize>) -> Result<(), String> {
        let mark = self.next;
        match condition {
            Expression::At(_, inner) | Expression::Called(_, inner) | Expression::Gave(_, inner) => {
                self.unless(inner, no)?
            }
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
            Expression::Unary(Unary::Not, inner) => match &**inner {
                Expression::ArrayIsset(array, key) => {
                    let array = self.first_operand(array, key)?;
                    let key = self.operand(key)?;
                    no.push(self.jump(Instruction::JumpIfIsset { array, key, to: 0 }));
                }
                _ => {
                    let value = self.operand(inner)?;
                    no.push(self.jump(Instruction::JumpIfNotZero { value, to: 0 }));
                }
            },
            Expression::ArrayIsset(array, key) => {
                let array = self.first_operand(array, key)?;
                let key = self.operand(key)?;
                no.push(self.jump(Instruction::JumpUnlessIsset { array, key, to: 0 }));
            }
            Expression::Cast(Type::Bool, value) => match beneath(value) {
                // Only a comparison says whether to jump.
                Expression::Mixed(operator, left, right)
                    if (MixedOperator::Equal as u8..=MixedOperator::GreaterOrEqual as u8)
                        .contains(&(*operator as u8))
                        && !writes(right) =>
                {
                    let operator = *operator as u8;
                    let (mut left, right) = self.ints(left, right)?;
                    // A comparison jumps on two values, or on a value and then a number or a word.
                    if !matches!(left.side, Side::Value(_)) {
                        left = self.boxed_operand(left)?;
                    }
                    let test = jump_of_ints(operator, left.side, right.side)?;
                    let test = self.jump(test);
                    no.push(test);
                    let answer = self.take(File::Value)?;
                    self.operator(operator, answer, left, right)?;
                    let value = self.take(File::Word)?;
                    self.instructions.push(Instruction::CastBool { to: value, from: answer });
                    no.push(self.jump(Instruction::JumpIfZero { value, to: 0 }));
                    let past = self.here();
                    if let Some(
                        Instruction::JumpEqual { yes, .. }
                        | Instruction::JumpEqualImmediate { yes, .. }
                        | Instruction::JumpEqualWord { yes, .. }
                        | Instruction::JumpNotEqual { yes, .. }
                        | Instruction::JumpNotEqualImmediate { yes, .. }
                        | Instruction::JumpNotEqualWord { yes, .. }
                        | Instruction::JumpLess { yes, .. }
                        | Instruction::JumpLessImmediate { yes, .. }
                        | Instruction::JumpLessWord { yes, .. }
                        | Instruction::JumpLessOrEqual { yes, .. }
                        | Instruction::JumpLessOrEqualImmediate { yes, .. }
                        | Instruction::JumpLessOrEqualWord { yes, .. }
                        | Instruction::JumpGreater { yes, .. }
                        | Instruction::JumpGreaterImmediate { yes, .. }
                        | Instruction::JumpGreaterWord { yes, .. }
                        | Instruction::JumpGreaterOrEqual { yes, .. }
                        | Instruction::JumpGreaterOrEqualImmediate { yes, .. }
                        | Instruction::JumpGreaterOrEqualWord { yes, .. },
                    ) = self.instructions.get_mut(test)
                    {
                        *yes = past;
                    }
                }
                _ => {
                    let value = self.operand(condition)?;
                    no.push(self.jump(Instruction::JumpIfZero { value, to: 0 }));
                }
            },
            Expression::Binary(operator, Type::Int | Type::Bool, left, right) if is_comparison(*operator) => {
                let jump = self.compare(*operator, left, right)?;
                no.push(self.jump(jump));
            }
            Expression::Binary(
                operator @ (Binary::Less | Binary::LessOrEqual | Binary::Greater | Binary::GreaterOrEqual),
                Type::Float,
                left,
                right,
            ) => {
                let operator = *operator;
                let left = self.first_operand(left, right)?;
                let right = self.operand(right)?;
                no.push(self.jump(match operator {
                    Binary::Less => Instruction::JumpUnlessFloatLess { left, right, to: 0 },
                    Binary::LessOrEqual => Instruction::JumpUnlessFloatLessOrEqual { left, right, to: 0 },
                    Binary::Greater => Instruction::JumpUnlessFloatLess { left: right, right: left, to: 0 },
                    _ => Instruction::JumpUnlessFloatLessOrEqual { left: right, right: left, to: 0 },
                }));
            }
            _ => {
                let value = self.operand(condition)?;
                no.push(self.jump(Instruction::JumpIfZero { value, to: 0 }));
            }
        }
        self.next = mark;

        Ok(())
    }

    /// Works out the operands of an operator on two values of any type, whose right one writes no local. A variable or
    /// an `int` is read where it is, so two `int`s cost one instruction.
    fn ints<'expression>(
        &mut self,
        left: &'expression Expression,
        right: &'expression Expression,
    ) -> Result<(Operand<'expression>, Operand<'expression>), String> {
        Ok((self.side(left)?, self.side(right)?))
    }

    fn side<'expression>(&mut self, value: &'expression Expression) -> Result<Operand<'expression>, String> {
        if let Some((at, unset)) = self.variable(value)? {
            return Ok(Operand { side: Side::Value(at), instead: unset.then_some(value) });
        }
        if let Expression::Boxed(Type::Int, number) = beneath(value) {
            return Ok(match immediate(number) {
                Some(written) => Operand { side: Side::Number(written), instead: Some(value) },
                None => Operand { side: Side::Word(self.operand(number)?), instead: None },
            });
        }

        Ok(Operand { side: Side::Value(self.operand(value)?), instead: None })
    }

    /// The operand in a register of any value.
    fn boxed_operand<'expression>(&mut self, operand: Operand<'expression>) -> Result<Operand<'expression>, String> {
        let at = match (operand.instead, operand.side) {
            (Some(value), _) => self.operand(value)?,
            (None, Side::Value(at)) => at,
            // The word is worked out already, and working the expression out again would run it twice.
            (None, Side::Word(from)) => {
                let to = self.take(File::Value)?;
                self.instructions.push(Instruction::Box { to, from });
                to
            }
            (None, Side::Number(_)) => return Err("A written number with no expression".to_owned()),
        };

        Ok(Operand { side: Side::Value(at), instead: None })
    }

    /// The register of the variable that `value` reads, and whether the read may find nothing there.
    fn variable(&self, value: &Expression) -> Result<Option<(Register, bool)>, String> {
        let (local, unset) = match beneath(value) {
            Expression::Runtime("sharp_defined", _, read) => match read.as_slice() {
                [Expression::Local(local)] => (*local, true),
                _ => return Ok(None),
            },
            Expression::Runtime("sharp_variable", _, read) => match read.as_slice() {
                [Expression::Local(local), ..] => (*local, true),
                _ => return Ok(None),
            },
            Expression::Local(local) => (*local, false),
            _ => return Ok(None),
        };
        let slot = self.local(local)?;

        Ok((slot.file == File::Value).then_some((slot.at, unset)))
    }

    /// The operator on any two values, for the operands that were not two `int`s with an answer in range.
    fn operator(&mut self, operator: u8, to: Register, left: Operand<'_>, right: Operand<'_>) -> Result<(), String> {
        let (Side::Value(left), Side::Value(right)) = (self.boxed_operand(left)?.side, self.boxed_operand(right)?.side)
        else {
            return Err("An operand with no value".to_owned());
        };
        self.instructions.push(Instruction::Operator { operator, to, left, right });

        Ok(())
    }

    /// The jump taken when the comparison of two `int`s does not hold.
    fn compare(&mut self, operator: Binary, left: &Expression, right: &Expression) -> Result<Instruction, String> {
        if let Some(right) = immediate(right) {
            let left = self.operand(left)?;

            return Ok(match operator {
                Binary::Equal => Instruction::JumpUnlessEqualImmediate { left, right, to: 0 },
                Binary::NotEqual => Instruction::JumpUnlessNotEqualImmediate { left, right, to: 0 },
                Binary::Less => Instruction::JumpUnlessLessImmediate { left, right, to: 0 },
                Binary::LessOrEqual => Instruction::JumpUnlessLessOrEqualImmediate { left, right, to: 0 },
                Binary::Greater => Instruction::JumpUnlessGreaterImmediate { left, right, to: 0 },
                _ => Instruction::JumpUnlessGreaterOrEqualImmediate { left, right, to: 0 },
            });
        }
        let left = self.first_operand(left, right)?;
        let right = self.operand(right)?;

        Ok(match operator {
            Binary::Equal => Instruction::JumpUnlessEqual { left, right, to: 0 },
            Binary::NotEqual => Instruction::JumpUnlessNotEqual { left, right, to: 0 },
            Binary::Less => Instruction::JumpUnlessLess { left, right, to: 0 },
            Binary::LessOrEqual => Instruction::JumpUnlessLessOrEqual { left, right, to: 0 },
            Binary::Greater => Instruction::JumpUnlessLess { left: right, right: left, to: 0 },
            _ => Instruction::JumpUnlessLessOrEqual { left: right, right: left, to: 0 },
        })
    }

    /// The register that holds the expression's value: a local's own, or a new one.
    fn operand(&mut self, expression: &Expression) -> Result<Register, String> {
        match expression {
            Expression::Local(local) => Ok(self.local(*local)?.at),
            Expression::At(_, inner) | Expression::Called(_, inner) | Expression::Gave(_, inner) => self.operand(inner),
            _ => {
                let file = self.file_of(expression)?;
                let at = self.take(file)?;
                self.write_to(expression, Slot { file, at })?;

                Ok(at)
            }
        }
    }

    /// The left operand, copied when the right one writes a local.
    fn first_operand(&mut self, left: &Expression, right: &Expression) -> Result<Register, String> {
        if !writes(right) {
            return self.operand(left);
        }
        let file = self.file_of(left)?;
        let at = self.take(file)?;
        self.write_to(left, Slot { file, at })?;

        Ok(at)
    }

    fn copy(&mut self, to: Slot, from: Register) {
        self.instructions.push(match to.file {
            File::Word => Instruction::Copy { to: to.at, from },
            File::Value => Instruction::CopyValue { to: to.at, from },
        });
    }

    fn write_to(&mut self, expression: &Expression, into: Slot) -> Result<(), String> {
        let mark = self.next;
        let to = into.at;
        match expression {
            Expression::Int(value) => self.instructions.push(Instruction::Constant { to, word: *value }),
            Expression::Float(value) => {
                self.instructions.push(Instruction::Constant { to, word: value.to_bits().cast_signed() });
            }
            Expression::Bool(value) => {
                self.instructions.push(Instruction::Constant { to, word: i64::from(*value) });
            }
            Expression::Text(text) => {
                let text = self.text(text);
                self.instructions.push(Instruction::Text { to, text });
            }
            Expression::Local(local) => {
                let from = self.local(*local)?.at;
                self.copy(into, from);
            }
            Expression::Given(symbol @ ("sharp_eval" | "sharp_include" | "sharp_require"), _, arguments) => {
                self.run_text(symbol, arguments, to)?;
            }
            Expression::Runtime("sharp_left_out", _, held) => {
                let [Expression::Int(local), Expression::Int(position)] = held.as_slice() else {
                    return Err("A parameter with no place".to_owned());
                };
                let (local, position) = (place(*local)?, place(*position)?);
                self.instructions.push(Instruction::LeftOut { to, local, position });
            }
            Expression::Runtime(symbol @ ("sharp_spread_get" | "sharp_spread_has"), _, held) => {
                let [ordered, Expression::Int(at)] = held.as_slice() else {
                    return Err("An argument with no place".to_owned());
                };
                let (array, at) = (self.shared_part(Some(ordered))?, place(*at)?);
                self.instructions.push(if *symbol == "sharp_spread_has" {
                    Instruction::SpreadHas { to, array, at }
                } else {
                    Instruction::SpreadGet { to, array, at }
                });
            }
            Expression::Given("sharp_variables", _, held) => {
                let scope = self.scope(held)?;
                self.instructions.push(Instruction::Variables { to, scope });
            }
            Expression::Given("sharp_compact", _, passed) => {
                let [held, named, Expression::Text(file), Expression::Int(line)] = passed.as_slice() else {
                    return Err("A `compact` of no variables".to_owned());
                };
                let held = self.operand(held)?;
                let named = self.operand(named)?;
                let file = self.text(file);
                let line = u32::try_from(*line).unwrap_or_default();
                self.instructions.push(Instruction::Compact { to, held, named, file, line });
            }
            Expression::Assign(local, value) => {
                let local = self.local(*local)?;
                self.write_to(value, local)?;
                self.copy(into, local.at);
            }
            Expression::Replace(local, value) => {
                let local = self.local(*local)?;
                let new = Slot { file: local.file, at: self.take(local.file)? };
                self.write_to(value, new)?;
                self.copy(into, local.at);
                self.copy(local, new.at);
            }
            Expression::Around(before, value, after) => {
                self.statements(before)?;
                // Held apart, since a statement after may write the local the value goes to.
                let held = Slot { file: into.file, at: self.take(into.file)? };
                self.write_to(value, held)?;
                self.statements(after)?;
                self.copy(into, held.at);
            }
            Expression::Throw(exception, _) => {
                return self.statement(&Statement::Throw((**exception).clone()));
            }
            Expression::Then(first, second) => {
                let file = self.file_of(first)?;
                let unused = Slot { file, at: self.take(file)? };
                self.write_to(first, unused)?;
                self.write_to(second, into)?;
            }
            Expression::Unary(operator, value) => {
                let from = self.operand(value)?;
                self.instructions.push(Instruction::Unary { operator: *operator, to, from });
            }
            Expression::IntToFloat(value) => {
                let from = self.operand(value)?;
                self.instructions.push(Instruction::ToFloat { to, from });
            }
            Expression::FloatToInt(value) => {
                let from = self.operand(value)?;
                self.instructions.push(Instruction::ToInt { to, from });
            }
            Expression::Binary(operator, kind, left, right) => self.binary(*operator, *kind, left, right, to)?,
            Expression::And(..) | Expression::Or(..) => {
                let mut no = Vec::new();
                self.unless(expression, &mut no)?;
                self.instructions.push(Instruction::Constant { to, word: 1 });
                let after = self.jump(Instruction::Jump { to: 0 });
                self.land(&no, self.here());
                self.instructions.push(Instruction::Constant { to, word: 0 });
                self.land(&[after], self.here());
            }
            Expression::Conditional(condition, then, otherwise) => {
                let mut no = Vec::new();
                self.unless(condition, &mut no)?;
                self.write_to(then, into)?;
                let after = self.jump(Instruction::Jump { to: 0 });
                self.land(&no, self.here());
                self.write_to(otherwise, into)?;
                self.land(&[after], self.here());
            }
            Expression::Call(function, arguments) => {
                let callee = self.program.functions.get(function.0).ok_or("A call of no function")?;
                let (parameters, _) = slots(callee)?;
                let parameters = parameters.get(..arguments.len()).ok_or("A call with too many arguments")?;
                let files = parameters.iter().map(|slot| slot.file);
                let [words, values] = self.arguments(&files.zip(arguments).collect::<Vec<_>>())?;
                let function = function.0 as u32;
                self.call_out(Instruction::Call { function, words, values, to: into })?;
            }
            Expression::Invoke(slot, _, arguments) => {
                let mut files = Vec::with_capacity(arguments.len());
                for argument in arguments {
                    files.push((self.file_of(argument)?, argument));
                }
                let [words, values] = self.arguments(&files)?;
                // The object is the first argument, so the callee's first value.
                let (slot, object) = (advance(0, *slot)?, values);
                self.call_out(Instruction::Invoke { slot, object, words, values, to: into })?;
            }
            Expression::Runtime(operators::NOT, _, passed) => {
                let [value] = passed.as_slice() else {
                    return Err("`~` of no one value".to_owned());
                };
                let from = self.operand(value)?;
                self.instructions.push(Instruction::BitNot { to, from });
            }
            Expression::Runtime("sharp_yield", _, passed) => {
                let (value, key) = passed.split_last().ok_or("A `yield` of nothing")?;
                let held = self.take(File::Value)?;
                self.write_to(value, Slot { file: File::Value, at: held })?;
                let key = match key.first() {
                    Some(key) => {
                        let at = self.take(File::Value)?;
                        self.write_to(key, Slot { file: File::Value, at })?;
                        at
                    }
                    None => NONE,
                };
                let at = self.instructions.len();
                self.instructions.push(Instruction::Yield { to, key, value: held, dropped: u32::MAX });
                self.closed(at, to)?;
            }
            Expression::Runtime("sharp_yield_from", _, passed) => {
                let from = passed.first().ok_or("A `yield from` of nothing")?;
                let held = self.take(File::Value)?;
                self.write_to(from, Slot { file: File::Value, at: held })?;
                let sent = self.take(File::Value)?;
                let position = self.take(File::Word)?;
                self.instructions.push(Instruction::Constant { to: position, word: 0 });
                let at = self.instructions.len();
                self.instructions.push(Instruction::YieldFrom { to, from: held, sent, position, dropped: u32::MAX });
                self.closed(at, to)?;
            }
            Expression::Runtime("sharp_property", _, passed)
                if let [object, Expression::Text(name), Expression::Text(file), Expression::Boxed(_, line)] =
                    passed.as_slice()
                    && let Expression::Int(line) = **line =>
            {
                // A script's variable is read where it is, since the read looks for itself whether it is set.
                let variable = match object {
                    Expression::Runtime("sharp_defined", _, read) => match read.as_slice() {
                        [local @ Expression::Local(_)] => local,
                        _ => object,
                    },
                    _ => object,
                };
                let held = self.operand(variable)?;
                let (name, file) = (self.text(name), self.text(file));
                let line = u32::try_from(line).map_err(|_| "A line past the last one")?;
                self.instructions.push(Instruction::Property { to, held, name, file, line });
            }
            Expression::Runtime("sharp_library_row", _, passed) => {
                let Some((Expression::Int(number), arguments)) = passed.split_first() else {
                    return Err("A call of the library names no row".to_owned());
                };
                let number = Expression::Text(number.to_string().into_bytes());
                self.call_named(std::iter::once(&number), By::Row, arguments, to)?;
            }
            Expression::Runtime("sharp_library_row_from", _, passed) => {
                let [Expression::Int(number), class, called, arguments @ ..] = passed.as_slice() else {
                    return Err("A call of the library names no row and caller".to_owned());
                };
                let number = Expression::Text(number.to_string().into_bytes());
                self.call_named([&number, class, called].into_iter(), By::RowFrom, arguments, to)?;
            }
            Expression::Runtime(
                symbol @ ("sharp_call_function"
                | "sharp_call_static"
                | "sharp_new"
                | "sharp_call_scoped"
                | "sharp_class_name"
                | "sharp_look"
                | "sharp_unhandled_match"
                | "sharp_clone"
                | "sharp_call_computed"
                | "sharp_static_found"
                | "sharp_static_keep"
                | "sharp_property"
                | "sharp_property_set"
                | "sharp_property_isset"
                | "sharp_property_unset"
                | "sharp_to_array"
                | "sharp_to_object"
                | "sharp_std_class_new"
                | "sharp_declare"
                | "sharp_bind_class"
                | "sharp_unpack"
                | "sharp_iterable"
                | "sharp_unreferenced"
                | "sharp_yielded"
                | "sharp_unset_path"
                | "sharp_sited"
                | "sharp_call_value"
                | "sharp_spread"
                | "sharp_new_of"
                | "sharp_callable"
                | "sharp_exit"
                | "sharp_arm"
                | "sharp_silence"
                | "sharp_unsilence"),
                _,
                passed,
            ) => {
                let by = match *symbol {
                    "sharp_call_static" => By::Static,
                    "sharp_new" => By::New,
                    "sharp_call_scoped" => By::Scoped,
                    "sharp_class_name" => By::ClassName,
                    "sharp_look" => By::Look,
                    "sharp_unhandled_match" => By::Unhandled,
                    "sharp_clone" => By::Clone,
                    "sharp_call_computed" => By::Computed,
                    "sharp_static_found" => By::StaticFound,
                    "sharp_static_keep" => By::StaticKeep,
                    "sharp_property" => By::Property,
                    "sharp_property_set" => By::Set,
                    "sharp_property_isset" => By::Isset,
                    "sharp_property_unset" => By::Remove,
                    "sharp_to_array" => By::ToArray,
                    "sharp_to_object" => By::ToObject,
                    "sharp_std_class_new" => By::StdClass,
                    "sharp_declare" => By::Declare,
                    "sharp_bind_class" => By::Bind,
                    "sharp_unpack" => By::Unpack,
                    "sharp_iterable" => By::Iterable,
                    "sharp_unreferenced" => By::Unreferenced,
                    "sharp_yielded" => By::Yielded,
                    "sharp_unset_path" => By::Unset,
                    "sharp_sited" => By::Sited,
                    "sharp_silence" => By::Silence,
                    "sharp_exit" => By::Exit,
                    "sharp_arm" => By::Arm,
                    "sharp_unsilence" => By::Unsilence,
                    "sharp_call_value" => By::Value,
                    "sharp_spread" => By::Ordered,
                    "sharp_new_of" => By::NewOf,
                    "sharp_callable" => By::Callable,
                    _ => By::Function,
                };
                let parts = match by {
                    By::Look
                    | By::Property
                    | By::Set
                    | By::Isset
                    | By::Remove
                    | By::ToArray
                    | By::ToObject
                    | By::StdClass
                    | By::Declare
                    | By::Bind
                    | By::Unpack
                    | By::Iterable
                    | By::Unreferenced
                    | By::Yielded
                    | By::Unset
                    | By::Sited
                    | By::Value
                    | By::NewOf
                    | By::Silence
                    | By::Exit
                    | By::Arm
                    | By::Unsilence
                    | By::Callable
                    | By::Clone
                    | By::Computed
                    | By::StaticFound
                    | By::StaticKeep
                    | By::Unhandled => 0,
                    By::Static | By::Scoped => 2,
                    // The function's name, then the file and line of the call.
                    By::Function => 3,
                    _ => 1,
                };
                let (named, arguments) = passed.split_at_checked(parts).ok_or("A call of no name")?;
                self.call_named(named.iter(), by, arguments, to)?;
            }
            Expression::Mutate("sharp_array_share" | "sharp_mixed_share", place, passed, _) => {
                let key = self.shared_part(passed.first())?;
                self.in_place(place, |array| Instruction::ShareEntry { to, array, key })?;
            }
            Expression::Mutate("sharp_array_bind" | "sharp_mixed_bind", place, passed, _) => {
                let key = self.shared_part(passed.first())?;
                let shared = self.shared_part(passed.get(1))?;
                self.in_place(place, |array| Instruction::BindEntry { array, key: Some(key), shared })?;
            }
            Expression::Mutate("sharp_array_bind_next" | "sharp_mixed_bind_next", place, passed, _) => {
                let shared = self.shared_part(passed.first())?;
                self.in_place(place, |array| Instruction::BindEntry { array, key: None, shared })?;
            }
            Expression::Mutate("sharp_array_unset" | "sharp_offset_unset", place, passed, _) => {
                let key = self.shared_part(passed.first())?;
                self.in_place(place, |array| Instruction::Remove { array, key })?;
            }
            Expression::Runtime("sharp_property_share", _, passed) => {
                let [object, Expression::Text(name)] = passed.as_slice() else {
                    return Err("A reference to a property of no name".to_owned());
                };
                let object = self.shared_part(Some(object))?;
                let name = self.text(name);
                self.instructions.push(Instruction::PropertyShare { to, object, name });
            }
            Expression::Runtime("sharp_call_spread", _, passed) => {
                let (from, given) = passed.split_last().ok_or("A call of no value")?;
                self.call_named(std::iter::once(from), By::Spread, given, to)?;
            }
            Expression::Runtime("sharp_new_spread", _, passed) => {
                self.call_named(std::iter::empty(), By::NewSpread, passed, to)?;
            }
            Expression::Runtime("sharp_shared_new", _, passed) => {
                let from = self.shared_part(passed.first())?;
                self.instructions.push(Instruction::SharedNew { to, from });
            }
            Expression::Runtime("sharp_shared_of", _, passed) => {
                let from = self.shared_part(passed.first())?;
                self.instructions.push(Instruction::SharedOf { to, from });
            }
            Expression::Runtime("sharp_superglobal", _, passed) => {
                let [Expression::Text(name)] = passed.as_slice() else {
                    return Err("A superglobal of no name".to_owned());
                };
                let name = self.text(name);
                self.instructions.push(Instruction::Superglobal { to, name });
            }
            Expression::Runtime("sharp_shared_get", _, passed) => {
                let from = self.shared_part(passed.first())?;
                self.instructions.push(Instruction::SharedRead { to, from });
            }
            Expression::Runtime("sharp_shared_set", _, passed) => {
                let shared = self.shared_part(passed.first())?;
                let from = self.shared_part(passed.get(1))?;
                self.instructions.push(Instruction::SharedWrite { shared, from });
                self.instructions.push(Instruction::Constant { to, word: 1 });
            }
            Expression::Runtime("sharp_unset" | "sharp_unwritten", ..) => {
                self.instructions.push(Instruction::Unset { to });
            }
            Expression::Runtime("sharp_variable", _, passed)
                if let [
                    Expression::Local(local),
                    Expression::Text(name),
                    Expression::Text(file),
                    Expression::Boxed(_, line),
                ] = passed.as_slice()
                    && let Expression::Int(line) = **line =>
            {
                let from = self.local(*local)?.at;
                let (name, file) = (self.text(name), self.text(file));
                let line = u32::try_from(line).map_err(|_| "A line past the last one")?;
                self.instructions.push(Instruction::Variable { to, from, name, file, line });
            }
            Expression::Runtime("sharp_defined", _, read) => {
                let Some(Expression::Local(local)) = read.first() else {
                    return Err("A read of no variable".to_owned());
                };
                let from = self.local(*local)?.at;
                self.instructions.push(Instruction::Defined { to, from });
            }
            Expression::Named(name, arguments) => {
                self.call_named(std::iter::once(&**name), By::Object, arguments, to)?;
            }
            Expression::Allocate(class) => self.allocate(*class, to)?,
            Expression::Case(class, index) => {
                let case = advance(0, *index)?;
                self.instructions.push(Instruction::Case { to, class: class.0 as u32, case });
            }
            Expression::Statics(class) => {
                self.instructions.push(Instruction::Case { to, class: class.0 as u32, case: 0 });
            }
            Expression::New(class, constructor, arguments) => {
                // The object is made apart, since an argument may read the local it goes to.
                let object = self.take(File::Value)?;
                self.allocate(*class, object)?;
                let callee = self.program.functions.get(constructor.0).ok_or("A call of no function")?;
                let (parameters, _) = slots(callee)?;
                let parameters = parameters.get(1..=arguments.len()).ok_or("A call with too many arguments")?;
                let count = |file| parameters.iter().filter(|slot| slot.file == file).count();
                let words = self.reserve(File::Word, count(File::Word))?;
                let values = self.reserve(File::Value, count(File::Value) + 1)?;
                self.instructions.push(Instruction::CopyValue { to: values, from: object });
                for (argument, parameter) in arguments.iter().zip(parameters) {
                    let first = if parameter.file == File::Word { words } else { values };
                    self.write_to(argument, Slot { file: parameter.file, at: first + parameter.at })?;
                }
                let gives = callee.returns.map_or(Ok(File::Word), file)?;
                let unused = Slot { file: gives, at: self.take(gives)? };
                let function = constructor.0 as u32;
                self.call_out(Instruction::Call { function, words, values, to: unused })?;
                self.copy(into, object);
            }
            Expression::IsWritten(object, _, at) => {
                let object = self.operand(object)?;
                self.instructions.push(Instruction::Written { to, object, at: advance(0, *at)? });
            }
            Expression::Runtime("sharp_is_written", _, read) => match read.as_slice() {
                [Expression::Field(object, _, at)] => {
                    let object = self.operand(object)?;
                    self.instructions.push(Instruction::Written { to, object, at: advance(0, *at)? });
                }
                _ => return Err("A check of what holds nothing that reads no property".to_owned()),
            },
            Expression::Field(object, class, at) => {
                let object = self.operand(object)?;
                self.get_field(object, *class, *at, to)?;
            }
            Expression::SetField(object, class, at, value) => {
                let object = self.first_operand(object, value)?;
                self.set_field(object, *class, *at, value)?;
                self.get_field(object, *class, *at, to)?;
            }
            Expression::Initialize(object, class, values) => {
                let held = self.take(File::Value)?;
                self.write_to(object, Slot { file: File::Value, at: held })?;
                for (at, value) in values {
                    self.set_field(held, *class, *at, value)?;
                }
                self.copy(into, held);
            }
            Expression::IsNull(value) if self.file_of(value)? == File::Value => {
                let from = self.operand(value)?;
                self.instructions.push(Instruction::IsNull { to, from });
            }
            Expression::Join(parts) => {
                let first = self.reserve(File::Value, parts.len())?;
                for (at, part) in (first..).zip(parts) {
                    self.write_to(part, Slot { file: File::Value, at })?;
                }
                let count = advance(0, parts.len())?;
                self.instructions.push(Instruction::Join { to, first, count });
            }
            Expression::IntToText(value) => {
                let from = self.operand(value)?;
                self.instructions.push(Instruction::IntToText { to, from });
            }
            Expression::TextLength(value) => {
                let from = self.operand(value)?;
                self.instructions.push(Instruction::TextLength { to, from });
            }
            Expression::Boxed(kind, value) => {
                if file(*kind)? == File::Value {
                    self.write_to(value, into)?;
                } else {
                    let from = self.operand(value)?;
                    self.instructions.push(match kind {
                        Type::Bool => Instruction::BoxBool { to, from },
                        Type::Float => Instruction::BoxFloat { to, from },
                        _ => Instruction::Box { to, from },
                    });
                }
            }
            // An object a value of any type holds is that value, which the interpreter keeps in a register of its own.
            Expression::Unboxed(Type::Object, value) => self.write_to(value, into)?,
            Expression::Cast(kind, value) => {
                let from = self.operand(value)?;
                self.instructions.push(match kind {
                    Type::Int => Instruction::CastInt { to, from },
                    Type::Text => Instruction::CastText { to, from },
                    Type::Float => Instruction::CastFloat { to, from },
                    Type::Bool => Instruction::CastBool { to, from },
                    // A checked value is an array or an object already.
                    Type::Array | Type::Object => Instruction::CopyValue { to, from },
                    _ => return Err("A cast to this type is not interpreted yet".to_owned()),
                });
            }
            Expression::Null(kind) if file(*kind)? == File::Value => {
                self.instructions.push(Instruction::Null { to });
            }
            Expression::Mixed(operator, left, right) => {
                let operator = *operator as u8;
                if writes(right) {
                    let left = self.first_operand(left, right)?;
                    let right = self.operand(right)?;
                    self.instructions.push(Instruction::Operator { operator, to, left, right });
                } else {
                    let (mut left, right) = self.ints(left, right)?;
                    // The instruction reads a value on one side at least.
                    if !matches!(left.side, Side::Value(_)) && !matches!(right.side, Side::Value(_)) {
                        left = self.boxed_operand(left)?;
                    }
                    let instruction = match (left.side, right.side) {
                        (Side::Value(left), Side::Value(right)) => {
                            Instruction::Ints { operator, to, left, right, done: 0 }
                        }
                        (Side::Value(left), Side::Number(right)) => {
                            Instruction::IntsImmediate { operator, to, left, right, done: 0 }
                        }
                        (Side::Value(left), Side::Word(right)) => {
                            Instruction::IntsWord { operator, to, left, right, done: 0 }
                        }
                        (Side::Word(left), Side::Value(right)) => {
                            Instruction::WordInts { operator, to, left, right, done: 0 }
                        }
                        (Side::Number(left), Side::Value(right)) => {
                            Instruction::IntsFrom { operator, to, left, right, done: 0 }
                        }
                        _ => return Err("An operator with no value".to_owned()),
                    };
                    let place = self.jump(of_one_operator(instruction));
                    self.operator(operator, to, left, right)?;
                    let past = self.here();
                    if let Some(
                        Instruction::Ints { done, .. }
                        | Instruction::IntsImmediate { done, .. }
                        | Instruction::IntsWord { done, .. }
                        | Instruction::WordInts { done, .. }
                        | Instruction::IntsFrom { done, .. }
                        | Instruction::AddInts { done, .. }
                        | Instruction::AddIntsImmediate { done, .. }
                        | Instruction::AddIntsWord { done, .. }
                        | Instruction::AddWordInts { done, .. }
                        | Instruction::AddIntsFrom { done, .. }
                        | Instruction::SubtractInts { done, .. }
                        | Instruction::SubtractIntsImmediate { done, .. }
                        | Instruction::SubtractIntsWord { done, .. }
                        | Instruction::SubtractWordInts { done, .. }
                        | Instruction::SubtractIntsFrom { done, .. }
                        | Instruction::MultiplyInts { done, .. }
                        | Instruction::MultiplyIntsImmediate { done, .. }
                        | Instruction::MultiplyIntsWord { done, .. }
                        | Instruction::MultiplyWordInts { done, .. }
                        | Instruction::MultiplyIntsFrom { done, .. }
                        | Instruction::RemainderInts { done, .. }
                        | Instruction::RemainderIntsImmediate { done, .. }
                        | Instruction::RemainderIntsWord { done, .. }
                        | Instruction::RemainderWordInts { done, .. }
                        | Instruction::RemainderIntsFrom { done, .. },
                    ) = self.instructions.get_mut(place)
                    {
                        *done = past;
                    }
                }
            }
            Expression::Instance(value, _, class, told) => {
                let from = self.operand(value)?;
                let (name, told) = (self.text(class), self.text(told));
                self.instructions.push(Instruction::Instance { to, from, name, told });
            }
            Expression::InstanceOf(value, class) => {
                let from = self.operand(value)?;
                let class = self.operand(class)?;
                self.instructions.push(Instruction::InstanceOf { to, from, class });
            }
            Expression::Checked(types, value, told, classes) => {
                let types = u16::try_from(*types).map_err(|_| "A check of more types than PHP has")?;
                let from = self.operand(value)?;
                let (told, classes) = (self.text(told), self.text(classes));
                self.instructions.push(Instruction::Check { mask: types, to, from, told, classes });
            }
            Expression::ArrayOf(items) if !items.is_empty() && literal_array(items).is_some() => {
                let literal = self.literals.len() as u32;
                self.literals.extend(literal_array(items));
                self.instructions.push(Instruction::Literal { to, literal });
            }
            Expression::ArrayOf(items) => {
                // The array is built apart, since a value may read the local it goes to.
                let array = self.take(File::Value)?;
                self.instructions.push(Instruction::NewArray { to: array });
                // The array holds what each item gave, so the next item takes the same registers.
                let item_mark = self.next;
                for item in items {
                    let instruction = match item {
                        Item::Next(value) => Instruction::Push { array, value: self.operand(value)? },
                        Item::Spread(values) => {
                            self.spread(array, values)?;
                            continue;
                        }
                        Item::At(key, value) => {
                            let key = self.first_operand(key, value)?;
                            Instruction::Insert { array, key, value: self.operand(value)? }
                        }
                    };
                    self.instructions.push(instruction);
                    self.next = item_mark;
                }
                self.copy(into, array);
            }
            Expression::ArrayGet(array, key) => {
                let array = self.first_operand(array, key)?;
                let key = self.operand(key)?;
                self.instructions.push(Instruction::Get { to, array, key });
            }
            Expression::ArrayIsset(array, key) => {
                let array = self.first_operand(array, key)?;
                let key = self.operand(key)?;
                self.instructions.push(Instruction::Isset { to, array, key });
            }
            Expression::ArrayCount(array) => {
                let array = self.operand(array)?;
                self.instructions.push(Instruction::Count { to, array });
            }
            Expression::At(_, value) | Expression::Called(_, value) => self.write_to(value, into)?,
            Expression::Gave(count, value) => {
                let from = self.instructions.len();
                self.write_to(value, into)?;
                // The call of the function is the last one written, after those that work out its arguments.
                let made = self
                    .instructions
                    .get(from..)
                    .and_then(|made| made.iter().rposition(|one| matches!(one, Instruction::Call { .. })));
                if let Some(at) = made {
                    let count = u16::try_from(*count).unwrap_or(u16::MAX);
                    self.gave.push(((from + at) as u32, count));
                }
            }
            // The interpreter's calls are on no stack a trace is read from, so its exceptions keep none.
            Expression::Runtime(
                symbol @ ("sharp_arguments_give"
                | "sharp_arguments_give_named"
                | "sharp_arguments_give_spread"
                | "sharp_arguments_take"
                | "sharp_arguments_count"
                | "sharp_arguments_all"
                | "sharp_arguments_at"),
                _,
                passed,
            ) => self.asked(symbol, passed, to)?,
            Expression::Runtime("sharp_trace", ..) => self.write_to(&Expression::ArrayOf(Vec::new()), into)?,
            Expression::Runtime("sharp_trace_text", ..) => {
                self.write_to(&Expression::Text(b"#0 {main}".to_vec()), into)?;
            }
            _ => return Err(format!("This expression is not interpreted yet: {expression:?}")),
        }
        self.next = mark;

        Ok(())
    }

    fn binary(
        &mut self,
        operator: Binary,
        kind: Type,
        left: &Expression,
        right: &Expression,
        to: Register,
    ) -> Result<(), String> {
        if kind == Type::Int
            && operator == Binary::Subtract
            && let Some(left) = immediate(left)
        {
            let right = self.operand(right)?;
            self.instructions.push(Instruction::SubtractFromImmediate { to, left, right });

            return Ok(());
        }
        if matches!(kind, Type::Int | Type::Bool)
            && let Some(right) = immediate(right)
        {
            let instruction: Option<fn(Register, Register, i32) -> Instruction> = match operator {
                Binary::Add => Some(|to, left, right| Instruction::AddImmediate { to, left, right }),
                Binary::Subtract => Some(|to, left, right| Instruction::SubtractImmediate { to, left, right }),
                Binary::Multiply => Some(|to, left, right| Instruction::MultiplyImmediate { to, left, right }),
                Binary::Remainder if right != 0 => {
                    Some(|to, left, right| Instruction::RemainderImmediate { to, left, right })
                }
                _ => None,
            };
            if let Some(instruction) = instruction {
                let left = self.operand(left)?;
                self.instructions.push(instruction(to, left, right));

                return Ok(());
            }
        }
        let left = self.first_operand(left, right)?;
        let right = self.operand(right)?;
        let instruction = match kind {
            Type::Int | Type::Bool => match operator {
                Binary::Add => Instruction::Add { to, left, right },
                Binary::Subtract => Instruction::Subtract { to, left, right },
                Binary::Multiply => Instruction::Multiply { to, left, right },
                Binary::Remainder => Instruction::Remainder { to, left, right },
                _ => Instruction::Int { operator, to, left, right },
            },
            Type::Float => Instruction::Float { operator, to, left, right },
            Type::Mixed => Instruction::Operate { operator, to, left, right },
            Type::Object if operator == Binary::Equal => Instruction::SameObject { to, left, right },
            Type::Object if operator == Binary::NotEqual => {
                self.instructions.push(Instruction::SameObject { to, left, right });
                Instruction::Unary { operator: Unary::Not, to, from: to }
            }
            Type::Text if operator == Binary::Equal => Instruction::TextEqual { to, left, right },
            Type::Text if operator == Binary::NotEqual => {
                self.instructions.push(Instruction::TextEqual { to, left, right });
                Instruction::Unary { operator: Unary::Not, to, from: to }
            }
            _ => return Err("An operator on this type is not interpreted yet".to_owned()),
        };
        self.instructions.push(instruction);

        Ok(())
    }
}

/// The array and the key of `if (!isset($array[$key])) .. else { $array[$key]++; }`, both locals.
fn counted(condition: &Expression, otherwise: &[Statement]) -> Option<(Local, Local)> {
    let Expression::Unary(Unary::Not, held) = condition else {
        return None;
    };
    let Expression::ArrayIsset(array, key) = &**held else {
        return None;
    };
    let (Expression::Local(array), Expression::Local(key)) = (&**array, &**key) else {
        return None;
    };
    let mut counting = otherwise.iter().filter(|statement| !matches!(statement, Statement::Line(_)));
    match (counting.next(), counting.next()) {
        (Some(Statement::ArrayIncrement(Place::Local(counted), Expression::Local(at))), None)
            if counted == array && at == key =>
        {
            Some((*array, *key))
        }
        _ => None,
    }
}

/// The instruction of the operator alone, where it is one of arithmetic.
fn of_one_operator(instruction: Instruction) -> Instruction {
    match instruction {
        Instruction::Ints { operator: 0, to, left, right, done } => Instruction::AddInts { to, left, right, done },
        Instruction::IntsImmediate { operator: 0, to, left, right, done } => {
            Instruction::AddIntsImmediate { to, left, right, done }
        }
        Instruction::IntsWord { operator: 0, to, left, right, done } => {
            Instruction::AddIntsWord { to, left, right, done }
        }
        Instruction::WordInts { operator: 0, to, left, right, done } => {
            Instruction::AddWordInts { to, left, right, done }
        }
        Instruction::IntsFrom { operator: 0, to, left, right, done } => {
            Instruction::AddIntsFrom { to, left, right, done }
        }
        Instruction::Ints { operator: 1, to, left, right, done } => Instruction::SubtractInts { to, left, right, done },
        Instruction::IntsImmediate { operator: 1, to, left, right, done } => {
            Instruction::SubtractIntsImmediate { to, left, right, done }
        }
        Instruction::IntsWord { operator: 1, to, left, right, done } => {
            Instruction::SubtractIntsWord { to, left, right, done }
        }
        Instruction::WordInts { operator: 1, to, left, right, done } => {
            Instruction::SubtractWordInts { to, left, right, done }
        }
        Instruction::IntsFrom { operator: 1, to, left, right, done } => {
            Instruction::SubtractIntsFrom { to, left, right, done }
        }
        Instruction::Ints { operator: 2, to, left, right, done } => Instruction::MultiplyInts { to, left, right, done },
        Instruction::IntsImmediate { operator: 2, to, left, right, done } => {
            Instruction::MultiplyIntsImmediate { to, left, right, done }
        }
        Instruction::IntsWord { operator: 2, to, left, right, done } => {
            Instruction::MultiplyIntsWord { to, left, right, done }
        }
        Instruction::WordInts { operator: 2, to, left, right, done } => {
            Instruction::MultiplyWordInts { to, left, right, done }
        }
        Instruction::IntsFrom { operator: 2, to, left, right, done } => {
            Instruction::MultiplyIntsFrom { to, left, right, done }
        }
        Instruction::Ints { operator: 4, to, left, right, done } => {
            Instruction::RemainderInts { to, left, right, done }
        }
        Instruction::IntsImmediate { operator: 4, to, left, right, done } => {
            Instruction::RemainderIntsImmediate { to, left, right, done }
        }
        Instruction::IntsWord { operator: 4, to, left, right, done } => {
            Instruction::RemainderIntsWord { to, left, right, done }
        }
        Instruction::WordInts { operator: 4, to, left, right, done } => {
            Instruction::RemainderWordInts { to, left, right, done }
        }
        Instruction::IntsFrom { operator: 4, to, left, right, done } => {
            Instruction::RemainderIntsFrom { to, left, right, done }
        }
        other => other,
    }
}

/// The jump of the comparison on two `int`s, for the sides its operands are on, yet to be told where it goes.
fn jump_of_ints(operator: u8, left: Side, right: Side) -> Result<Instruction, String> {
    Ok(match (operator, left, right) {
        (5 | 7, Side::Value(left), Side::Value(right)) => Instruction::JumpEqual { left, right, yes: 0, to: 0 },
        (5 | 7, Side::Value(left), Side::Number(right)) => {
            Instruction::JumpEqualImmediate { left, right, yes: 0, to: 0 }
        }
        (5 | 7, Side::Value(left), Side::Word(right)) => Instruction::JumpEqualWord { left, right, yes: 0, to: 0 },
        (6 | 8, Side::Value(left), Side::Value(right)) => Instruction::JumpNotEqual { left, right, yes: 0, to: 0 },
        (6 | 8, Side::Value(left), Side::Number(right)) => {
            Instruction::JumpNotEqualImmediate { left, right, yes: 0, to: 0 }
        }
        (6 | 8, Side::Value(left), Side::Word(right)) => Instruction::JumpNotEqualWord { left, right, yes: 0, to: 0 },
        (9, Side::Value(left), Side::Value(right)) => Instruction::JumpLess { left, right, yes: 0, to: 0 },
        (9, Side::Value(left), Side::Number(right)) => Instruction::JumpLessImmediate { left, right, yes: 0, to: 0 },
        (9, Side::Value(left), Side::Word(right)) => Instruction::JumpLessWord { left, right, yes: 0, to: 0 },
        (10, Side::Value(left), Side::Value(right)) => Instruction::JumpLessOrEqual { left, right, yes: 0, to: 0 },
        (10, Side::Value(left), Side::Number(right)) => {
            Instruction::JumpLessOrEqualImmediate { left, right, yes: 0, to: 0 }
        }
        (10, Side::Value(left), Side::Word(right)) => Instruction::JumpLessOrEqualWord { left, right, yes: 0, to: 0 },
        (11, Side::Value(left), Side::Value(right)) => Instruction::JumpGreater { left, right, yes: 0, to: 0 },
        (11, Side::Value(left), Side::Number(right)) => {
            Instruction::JumpGreaterImmediate { left, right, yes: 0, to: 0 }
        }
        (11, Side::Value(left), Side::Word(right)) => Instruction::JumpGreaterWord { left, right, yes: 0, to: 0 },
        (12, Side::Value(left), Side::Value(right)) => Instruction::JumpGreaterOrEqual { left, right, yes: 0, to: 0 },
        (12, Side::Value(left), Side::Number(right)) => {
            Instruction::JumpGreaterOrEqualImmediate { left, right, yes: 0, to: 0 }
        }
        (12, Side::Value(left), Side::Word(right)) => {
            Instruction::JumpGreaterOrEqualWord { left, right, yes: 0, to: 0 }
        }
        _ => return Err("A comparison with no value on its left".to_owned()),
    })
}
