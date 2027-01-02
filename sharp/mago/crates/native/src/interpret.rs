//! Runs the middle form without compiling it to machine code, for code that is made while a program runs.
//!
//! Each function becomes a list of instructions over numbered registers, its locals first, which one loop runs. An
//! `int`, a `float` or a `bool` is one word, as it is in compiled code, in a file of its own. A `string`, an array and
//! a value of any type are sharp/runtime's, in a second file, whose holders Rust counts.

#![expect(clippy::float_arithmetic, reason = "these are the running program's own `float`s")]

pub(crate) mod callable;
mod generator;
mod operators;
mod words;
mod write;

use std::cell::Cell;
use std::cell::OnceCell;
use std::io::Write;
use std::mem::ManuallyDrop;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::panic::resume_unwind;
use std::rc::Rc;
use std::sync::atomic::AtomicUsize;

use sharp_runtime::classes::std_class;
use sharp_runtime::compiled;
use sharp_runtime::ending;
use sharp_runtime::ini;
use sharp_runtime::library;
use sharp_runtime::library::Interpreted;
use sharp_runtime::library::Running;
use sharp_runtime::library::arguments;
use sharp_runtime::library::interpreting;
use sharp_runtime::listed;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::names;
use sharp_runtime::names::Words;
use sharp_runtime::offsets;
use sharp_runtime::shared;
use sharp_runtime::shared::Shared;
use sharp_runtime::spread;
use sharp_runtime::statics;
use sharp_runtime::throw;
use sharp_runtime::value::Key;
use sharp_runtime::value::Reference;
use sharp_runtime::value::Text;

use crate::eval;
use crate::mir::Binary;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Type;
use crate::mir::Unary;
use crate::php::REST;

/// Runs the program's `main` and writes what it prints to `output`. Gives `main`'s exit code.
///
/// # Errors
///
/// Returns the exception that ends the program, or the first construct that is not interpreted yet.
pub fn run(program: &Program, output: &mut impl Write) -> Result<i64, String> {
    match evaluate(program, output)? {
        Mixed::Int(exit) => Ok(exit),
        _ => Ok(0),
    }
}

/// Runs the program, and gives what its main function returns.
///
/// # Errors
///
/// Returns the first construct that is not interpreted yet, or what ended the program early.
pub fn evaluate(program: &Program, output: &mut impl Write) -> Result<Mixed, String> {
    Prepared::new(program)?.evaluate(output)
}

/// A program's instructions, which run again and again.
pub struct Prepared {
    written: Rc<Written>,
    main: usize,
    /// The variables of a text's top-level statements, and the register of the values file each is.
    variables: Vec<(Vec<u8>, Register)>,
    /// Which of the variables the text holds by reference, and the register of each one's shared value.
    shared: Vec<(usize, Register)>,
}

impl Prepared {
    /// Writes the program's instructions.
    ///
    /// # Errors
    ///
    /// Returns the first construct that is not interpreted yet.
    pub fn new(program: &Program) -> Result<Self, String> {
        Ok(Self {
            written: Rc::new(write::program(program)?),
            main: program.main.0,
            variables: Vec::new(),
            shared: Vec::new(),
        })
    }

    /// Says which classes the `catch`es of a text name.
    pub(crate) fn catches(&mut self, classes: Vec<Vec<u8>>) {
        // The instructions are its own until they first run.
        if let Some(written) = Rc::get_mut(&mut self.written) {
            written.caught = classes;
        }
    }

    /// Says which local of the first function each variable of a text is.
    pub(crate) fn binds(
        &mut self,
        program: &Program,
        variables: Vec<(Vec<u8>, Local)>,
        shared: Vec<(Vec<u8>, Local)>,
    ) -> Result<(), String> {
        let main = program.functions.get(self.main).ok_or("A program with no first function")?;
        let registers = write::registers(main)?;
        let register = |local: Local| registers.get(local.0).copied().ok_or("A variable of no local");
        let bound = variables.into_iter().map(|(name, local)| Ok((name, register(local)?)));
        self.variables = bound.collect::<Result<_, String>>()?;
        let shared = shared.into_iter().map(|(name, holder)| {
            let at = self.variables.iter().position(|(held, _)| *held == name).ok_or("A shared variable of no name")?;

            Ok((at, register(holder)?))
        });
        self.shared = shared.collect::<Result<_, String>>()?;

        Ok(())
    }

    /// Runs the first function in the scope of the code that runs it: each variable starts as `scope` holds it, and
    /// `scope` holds it as the text left it, also when the text ends early. `this` is the object of that code, or null.
    pub(crate) fn evaluate_in(
        &self,
        scope: &mut Array,
        this: Mixed,
        class: &[u8],
        output: &mut impl Write,
    ) -> Result<Mixed, String> {
        let key = |name: &[u8]| Key::Text(Text::new(name.to_vec()));
        let named = |key: &Key| {
            self.variables.iter().any(|(name, _)| matches!(key, Key::Text(text) if &**text == name.as_slice()))
        };
        let mut held: Vec<_> = self
            .variables
            .iter()
            .map(|(name, register)| {
                let value = if name == b"this" {
                    Some(this.clone())
                } else if name == REST {
                    let mut rest = Array::new();
                    for (key, value) in scope.iter().filter(|(key, _)| !named(key)) {
                        rest.insert(key, value);
                    }
                    Some(Mixed::Array(rest))
                } else {
                    scope.get(&key(name))
                };

                (*register, value.unwrap_or_else(unset))
            })
            .collect();
        held.extend(self.shared.iter().map(|&(_, register)| (register, Mixed::Null)));
        let returned = execute(&self.written, self.main, Vec::new(), &mut held, (class, &this), output);
        let returned = returned.map_err(Fault::message);
        for (&(at, _), (_, holder)) in self.shared.iter().zip(held.split_off(self.variables.len())) {
            // The register holds null where the text ended before it made the shared value.
            if let (Some(shared), Some((_, value))) = (Shared::of_value(&holder), held.get_mut(at)) {
                *value = shared.get();
            }
        }
        for ((name, _), (_, value)) in self.variables.iter().zip(held) {
            if name == b"this" {
                continue;
            }
            if name == REST {
                let gone: Vec<_> = scope.iter().map(|(key, _)| key).filter(|key| !named(key)).collect();
                for key in &gone {
                    scope.remove(key);
                }
                if let Mixed::Array(rest) = &value {
                    for (key, value) in rest.iter() {
                        scope.insert(key, value);
                    }
                }
                continue;
            }
            if is_unset(&value) {
                scope.remove(&key(name));
            } else {
                scope.insert(key(name), value);
            }
        }

        returned
    }

    /// A new object of the class, whose fields are null.
    pub(crate) fn instance(&self, class: usize, fields: usize) -> Mixed {
        let declared = self.written.declared.get(class).map_or(u32::MAX, Cell::get);
        let class = u32::try_from(class).unwrap_or(u32::MAX);

        Mixed::Object(Reference::instance(class, declared, fields))
    }

    /// Says what the table of names knows each class by, which its objects then say.
    pub(crate) fn declared_as(&mut self, declared: Vec<u32>) {
        if let Some(written) = Rc::get_mut(&mut self.written) {
            written.declared = declared.into_iter().map(Cell::new).collect();
        }
    }

    /// Says what declares each class a text writes inside a block or a function.
    pub(crate) fn declares(&self, later: Later) {
        self.written.later.get_or_init(|| later);
    }

    /// Runs one of the program's functions with these arguments, and gives what it returns.
    ///
    /// # Errors
    ///
    /// Returns what ended the program early.
    pub fn call(&self, function: usize, arguments: Vec<Mixed>, output: &mut impl Write) -> Result<Mixed, String> {
        execute(&self.written, function, arguments, &mut [], (&[], &Mixed::Null), output).map_err(Fault::message)
    }

    /// Runs the instructions, and gives what the main function returns.
    ///
    /// # Errors
    ///
    /// Returns what ended the program early.
    pub fn evaluate(&self, output: &mut impl Write) -> Result<Mixed, String> {
        self.call(self.main, Vec::new(), output)
    }
}

/// A register of a function's frame, in the file its type takes.
type Register = u16;

/// Which of a frame's two files a register is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum File {
    /// An `int`, a `float` or a `bool`.
    Word,
    /// A `string`, an array or a value of any type.
    Value,
}

#[derive(Clone, Copy)]
struct Slot {
    file: File,
    at: Register,
}

/// No register, where `foreach` has no key.
const NONE: Register = Register::MAX;

/// The words a register window holds where every function of the program fits, and where one does not. A window has a
/// size the compiler knows, so no register access is checked.
const NARROW: usize = 1 << 8;
const WIDE: usize = 1 << 16;

#[derive(Clone, Copy)]
enum Instruction {
    // The instructions on words alone come first, so their loop tells them from the others by one comparison.
    Constant {
        to: Register,
        word: i64,
    },
    Copy {
        to: Register,
        from: Register,
    },
    Add {
        to: Register,
        left: Register,
        right: Register,
    },
    Subtract {
        to: Register,
        left: Register,
        right: Register,
    },
    Multiply {
        to: Register,
        left: Register,
        right: Register,
    },
    Remainder {
        to: Register,
        left: Register,
        right: Register,
    },
    AddImmediate {
        to: Register,
        left: Register,
        right: i32,
    },
    SubtractImmediate {
        to: Register,
        left: Register,
        right: i32,
    },
    MultiplyImmediate {
        to: Register,
        left: Register,
        right: i32,
    },
    /// The remainder by a constant that is not 0.
    /// A number written in the text, less an `int`.
    SubtractFromImmediate {
        to: Register,
        left: i32,
        right: Register,
    },
    /// The test at a loop's bottom, which jumps back to `to` while it holds.
    LoopIfLess {
        left: Register,
        right: Register,
        to: u32,
    },
    LoopIfLessOrEqual {
        left: Register,
        right: Register,
        to: u32,
    },
    LoopIfLessImmediate {
        left: Register,
        right: i32,
        to: u32,
    },
    LoopIfLessOrEqualImmediate {
        left: Register,
        right: i32,
        to: u32,
    },
    RemainderImmediate {
        to: Register,
        left: Register,
        right: i32,
    },
    Int {
        operator: Binary,
        to: Register,
        left: Register,
        right: Register,
    },
    Float {
        operator: Binary,
        to: Register,
        left: Register,
        right: Register,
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
    ToInt {
        to: Register,
        from: Register,
    },
    Jump {
        to: u32,
    },
    JumpIfZero {
        value: Register,
        to: u32,
    },
    JumpIfNotZero {
        value: Register,
        to: u32,
    },
    JumpUnlessEqual {
        left: Register,
        right: Register,
        to: u32,
    },
    JumpUnlessNotEqual {
        left: Register,
        right: Register,
        to: u32,
    },
    JumpUnlessLess {
        left: Register,
        right: Register,
        to: u32,
    },
    JumpUnlessLessOrEqual {
        left: Register,
        right: Register,
        to: u32,
    },
    JumpUnlessEqualImmediate {
        left: Register,
        right: i32,
        to: u32,
    },
    JumpUnlessNotEqualImmediate {
        left: Register,
        right: i32,
        to: u32,
    },
    JumpUnlessLessImmediate {
        left: Register,
        right: i32,
        to: u32,
    },
    JumpUnlessLessOrEqualImmediate {
        left: Register,
        right: i32,
        to: u32,
    },
    JumpUnlessGreaterImmediate {
        left: Register,
        right: i32,
        to: u32,
    },
    JumpUnlessGreaterOrEqualImmediate {
        left: Register,
        right: i32,
        to: u32,
    },
    JumpUnlessFloatLess {
        left: Register,
        right: Register,
        to: u32,
    },
    JumpUnlessFloatLessOrEqual {
        left: Register,
        right: Register,
        to: u32,
    },
    /// Gives the globals the frame has back to their table. `kept` stays in its register too, as every one does when
    /// the frame leaves.
    Publish {
        kept: Register,
        leaving: bool,
    },
    /// Takes the frame's globals from their table.
    Load,
    Text {
        to: Register,
        text: u32,
    },
    CopyValue {
        to: Register,
        from: Register,
    },
    /// Calls the function, whose frame starts at these registers, where its arguments are.
    Call {
        function: u32,
        words: Register,
        values: Register,
        to: Slot,
    },
    Return {
        value: Register,
    },
    ReturnValue {
        value: Register,
    },
    Line {
        text: u32,
    },
    LineInt {
        from: Register,
    },
    LineValue {
        from: Register,
    },
    /// Writes the line, with a newline where it ends one.
    EndLine {
        breaks: bool,
    },
    /// The `string`s of the `count` registers from `first`, one after another.
    Join {
        to: Register,
        first: Register,
        count: Register,
    },
    IntToText {
        to: Register,
        from: Register,
    },
    TextLength {
        to: Register,
        from: Register,
    },
    /// `===` of two objects.
    SameObject {
        to: Register,
        left: Register,
        right: Register,
    },
    TextEqual {
        to: Register,
        left: Register,
        right: Register,
    },
    Box {
        to: Register,
        from: Register,
    },
    BoxBool {
        to: Register,
        from: Register,
    },
    BoxFloat {
        to: Register,
        from: Register,
    },
    CastInt {
        to: Register,
        from: Register,
    },
    CastText {
        to: Register,
        from: Register,
    },
    CastFloat {
        to: Register,
        from: Register,
    },
    CastBool {
        to: Register,
        from: Register,
    },
    /// PHP's operator on two values of any type, as sharp/runtime numbers it.
    /// An `Operator` of two `int`s, or of an `int` and a number written in the text, which skips to `done`, past the
    /// instructions after it that do the same for any value.
    Ints {
        operator: u8,
        to: Register,
        left: Register,
        right: Register,
        done: u32,
    },
    IntsImmediate {
        operator: u8,
        to: Register,
        left: Register,
        right: i32,
        done: u32,
    },
    /// `Ints` and its forms below for each operator of arithmetic, which a loop runs without reading which it is.
    AddInts {
        to: Register,
        left: Register,
        right: Register,
        done: u32,
    },
    AddIntsImmediate {
        to: Register,
        left: Register,
        right: i32,
        done: u32,
    },
    AddIntsWord {
        to: Register,
        left: Register,
        right: Register,
        done: u32,
    },
    AddWordInts {
        to: Register,
        left: Register,
        right: Register,
        done: u32,
    },
    AddIntsFrom {
        to: Register,
        left: i32,
        right: Register,
        done: u32,
    },
    SubtractInts {
        to: Register,
        left: Register,
        right: Register,
        done: u32,
    },
    SubtractIntsImmediate {
        to: Register,
        left: Register,
        right: i32,
        done: u32,
    },
    SubtractIntsWord {
        to: Register,
        left: Register,
        right: Register,
        done: u32,
    },
    SubtractWordInts {
        to: Register,
        left: Register,
        right: Register,
        done: u32,
    },
    SubtractIntsFrom {
        to: Register,
        left: i32,
        right: Register,
        done: u32,
    },
    MultiplyInts {
        to: Register,
        left: Register,
        right: Register,
        done: u32,
    },
    MultiplyIntsImmediate {
        to: Register,
        left: Register,
        right: i32,
        done: u32,
    },
    MultiplyIntsWord {
        to: Register,
        left: Register,
        right: Register,
        done: u32,
    },
    MultiplyWordInts {
        to: Register,
        left: Register,
        right: Register,
        done: u32,
    },
    MultiplyIntsFrom {
        to: Register,
        left: i32,
        right: Register,
        done: u32,
    },
    RemainderInts {
        to: Register,
        left: Register,
        right: Register,
        done: u32,
    },
    RemainderIntsImmediate {
        to: Register,
        left: Register,
        right: i32,
        done: u32,
    },
    RemainderIntsWord {
        to: Register,
        left: Register,
        right: Register,
        done: u32,
    },
    RemainderWordInts {
        to: Register,
        left: Register,
        right: Register,
        done: u32,
    },
    RemainderIntsFrom {
        to: Register,
        left: i32,
        right: Register,
        done: u32,
    },
    /// A comparison of two `int`s that jumps to `yes` or `to`, and goes on for any other value. Each comparison has its
    /// own, against a value, a number written in the text, or a word.
    JumpEqual {
        left: Register,
        right: Register,
        yes: u32,
        to: u32,
    },
    JumpEqualImmediate {
        left: Register,
        right: i32,
        yes: u32,
        to: u32,
    },
    JumpEqualWord {
        left: Register,
        right: Register,
        yes: u32,
        to: u32,
    },
    JumpNotEqual {
        left: Register,
        right: Register,
        yes: u32,
        to: u32,
    },
    JumpNotEqualImmediate {
        left: Register,
        right: i32,
        yes: u32,
        to: u32,
    },
    JumpNotEqualWord {
        left: Register,
        right: Register,
        yes: u32,
        to: u32,
    },
    JumpLess {
        left: Register,
        right: Register,
        yes: u32,
        to: u32,
    },
    JumpLessImmediate {
        left: Register,
        right: i32,
        yes: u32,
        to: u32,
    },
    JumpLessWord {
        left: Register,
        right: Register,
        yes: u32,
        to: u32,
    },
    JumpLessOrEqual {
        left: Register,
        right: Register,
        yes: u32,
        to: u32,
    },
    JumpLessOrEqualImmediate {
        left: Register,
        right: i32,
        yes: u32,
        to: u32,
    },
    JumpLessOrEqualWord {
        left: Register,
        right: Register,
        yes: u32,
        to: u32,
    },
    JumpGreater {
        left: Register,
        right: Register,
        yes: u32,
        to: u32,
    },
    JumpGreaterImmediate {
        left: Register,
        right: i32,
        yes: u32,
        to: u32,
    },
    JumpGreaterWord {
        left: Register,
        right: Register,
        yes: u32,
        to: u32,
    },
    JumpGreaterOrEqual {
        left: Register,
        right: Register,
        yes: u32,
        to: u32,
    },
    JumpGreaterOrEqualImmediate {
        left: Register,
        right: i32,
        yes: u32,
        to: u32,
    },
    JumpGreaterOrEqualWord {
        left: Register,
        right: Register,
        yes: u32,
        to: u32,
    },
    /// `Ints` whose right `int` is a word.
    IntsWord {
        operator: u8,
        to: Register,
        left: Register,
        right: Register,
        done: u32,
    },
    /// `Ints` whose left `int` is a word.
    WordInts {
        operator: u8,
        to: Register,
        left: Register,
        right: Register,
        done: u32,
    },
    /// `Ints` of a number written in the text and then a value.
    IntsFrom {
        operator: u8,
        to: Register,
        left: i32,
        right: Register,
        done: u32,
    },
    Operator {
        operator: u8,
        to: Register,
        left: Register,
        right: Register,
    },
    Instance {
        to: Register,
        from: Register,
        name: u32,
        told: u32,
    },
    InstanceOf {
        to: Register,
        from: Register,
        class: Register,
    },
    Check {
        mask: u16,
        to: Register,
        from: Register,
        told: u32,
        classes: u32,
    },
    Null {
        to: Register,
    },
    /// A new object of the class, whose fields are null.
    New {
        to: Register,
        class: u32,
        fields: Register,
    },
    Field {
        to: Register,
        object: Register,
        at: Register,
    },
    /// The object of an enum's case, or the one that holds a class's statics.
    Case {
        to: Register,
        class: u32,
        case: u16,
    },
    /// An operator only a text has, on two values of any type.
    Operate {
        operator: Binary,
        to: Register,
        left: Register,
        right: Register,
    },
    /// `~` of a value of any type.
    BitNot {
        to: Register,
        from: Register,
    },
    /// Leaves the field holding nothing, as before its first write.
    Unwrite {
        object: Register,
        at: Register,
    },
    /// Whether the parameter of the running function's first frame was given nothing.
    LeftOut {
        to: Register,
        local: u16,
        position: u16,
    },
    /// The argument at the parameter's position of what `sharp_spread` ordered, or null.
    SpreadGet {
        to: Register,
        array: Register,
        at: u16,
    },
    SpreadHas {
        to: Register,
        array: Register,
        at: u16,
    },
    Written {
        to: Register,
        object: Register,
        at: Register,
    },
    SetField {
        object: Register,
        at: Register,
        from: Register,
    },
    /// The property's value, which the property holds no more when it is an array.
    TakeField {
        to: Register,
        object: Register,
        at: Register,
    },
    /// Gives the property back the array taken from it.
    PutField {
        object: Register,
        at: Register,
        from: Register,
    },
    /// `unset` of the key of what the register holds.
    Remove {
        array: Register,
        key: Register,
    },
    PropertyShare {
        to: Register,
        object: Register,
        name: u32,
    },
    /// Calls the function the class of the object holds in the slot, as `Call` does.
    Invoke {
        slot: Register,
        object: Register,
        words: Register,
        values: Register,
        to: Slot,
    },
    /// Calls what the table of names holds, with the `count` values from `first`.
    CallNamed {
        to: Register,
        /// The text of the function's, method's or class's name. A static method's name follows its class's.
        name: u32,
        by: By,
        first: Register,
        count: Register,
    },
    /// `eval`, `include` or `require` in a text.
    /// PHP's `get_defined_vars` in a text.
    Variables {
        to: Register,
        scope: u32,
    },
    /// PHP's `compact` of the variables `held` has, for the names in `named`.
    Compact {
        to: Register,
        held: Register,
        named: Register,
        file: u32,
        line: u32,
    },
    Run {
        to: Register,
        runs: eval::Runs,
        /// The register of the text, or of the file's path.
        code: Register,
        once: bool,
        /// What `__FILE__` gives in an `eval`'s text.
        file: u32,
        scope: u32,
    },
    /// Makes a variable of a text unset.
    Unset {
        to: Register,
    },
    /// Throws the object to the innermost `try`, or else to the compiled code that runs the text.
    Throw {
        from: Register,
    },
    /// Throws what a `__destruct` threw as the statement before let its object go.
    Pending,
    /// Opens a `try`: what is thrown until its end is held in `exception`, and goes on at `to`.
    Try {
        exception: Register,
        to: u32,
    },
    /// Closes the innermost `try`.
    EndTry,
    /// Goes on at `to` where the exception is of the class a `catch` names.
    CatchIf {
        exception: Register,
        name: u32,
        to: u32,
    },
    /// `$held->name` where the name is written out, with the line its warning names. It reads the object where it is,
    /// with no holder of its own.
    Property {
        to: Register,
        held: Register,
        name: u32,
        file: u32,
        line: u32,
    },
    /// Reads a variable of a text, which warns and is null where it is unset.
    Variable {
        to: Register,
        from: Register,
        name: u32,
        file: u32,
        line: u32,
    },
    /// Reads a variable of a text, which is null where it is unset.
    Defined {
        to: Register,
        from: Register,
    },
    ShareEntry {
        to: Register,
        array: Register,
        key: Register,
    },
    BindEntry {
        array: Register,
        key: Option<Register>,
        shared: Register,
    },
    SharedNew {
        to: Register,
        from: Register,
    },
    SharedOf {
        to: Register,
        from: Register,
    },
    /// The holder every function shares of the superglobal of the name.
    Superglobal {
        to: Register,
        name: u32,
    },
    SharedRead {
        to: Register,
        from: Register,
    },
    SharedWrite {
        shared: Register,
        from: Register,
    },
    IsNull {
        to: Register,
        from: Register,
    },
    /// Writes a `string` to the output.
    Echo {
        from: Register,
    },
    Literal {
        to: Register,
        literal: u32,
    },
    NewArray {
        to: Register,
    },
    Push {
        array: Register,
        value: Register,
    },
    /// Puts an array's entries at the end of `array`, then goes on at `done`. A `Traversable` object goes on with the
    /// loop that walks it.
    Spread {
        array: Register,
        values: Register,
        done: u32,
    },
    /// The entry a spread `Traversable` gives, numbered anew unless its key is a string.
    SpreadEntry {
        array: Register,
        key: Register,
        value: Register,
    },
    Insert {
        array: Register,
        key: Register,
        value: Register,
    },
    Increment {
        array: Register,
        key: Register,
    },
    Get {
        to: Register,
        array: Register,
        key: Register,
    },
    Isset {
        to: Register,
        array: Register,
        key: Register,
    },
    JumpIfIsset {
        array: Register,
        key: Register,
        to: u32,
    },
    JumpUnlessIsset {
        array: Register,
        key: Register,
        to: u32,
    },
    /// `$array[$key]++` of an entry that is set, which jumps to `to`, and nothing of one that is not: one lookup for
    /// `if (!isset(..)) .. else ..++`.
    IncrementSet {
        array: Register,
        key: Register,
        to: u32,
    },
    Count {
        to: Register,
        array: Register,
    },
    /// Writes the entry at the word `position` of the array and moves past it, or jumps when there is none.
    Next {
        array: Register,
        position: Register,
        key: Register,
        value: Register,
        /// Where a walk of a value of any type warns: its file and then its line in the texts, or none for an array.
        site: u32,
        to: u32,
    },
    /// Stops a generator's function, which gives the key and the value, and writes what `send` gives to `to`.
    Yield {
        to: Register,
        key: Register,
        value: Register,
        /// Where the function goes on when its generator is dropped here, or `u32::MAX` where no `finally` is open.
        dropped: u32,
    },
    /// Gives each entry of `from` as a `yield` does, and then writes what `from` returns to `to`.
    YieldFrom {
        to: Register,
        from: Register,
        sent: Register,
        position: Register,
        dropped: u32,
    },
}

/// One function's instructions, and the registers its frame takes for values.
/// How `CallNamed` finds what it calls.
#[derive(Debug, Clone, Copy)]
enum By {
    /// A call of a value with the arguments of an array.
    Spread,
    /// A `new` of the class with the arguments of an array.
    NewSpread,
    /// The function of a row of the library.
    Row,
    /// The same, for one that reads which class calls it.
    RowFrom,
    /// The closure of what `(...)` follows.
    Callable,
    /// The property a value of any type holds under a name.
    Property,
    /// A write to it.
    Set,
    /// Its `isset`.
    Isset,
    /// Its `unset`.
    Remove,
    /// The first value as PHP's `(array)` casts it.
    ToArray,
    ToObject,
    Bind,
    NewOf,
    /// A new `stdClass`.
    StdClass,
    /// Declares the class of the number the text writes inside a block or a function.
    Declare,
    /// The `...` before an argument no parameter takes.
    Unpack,
    /// What a `foreach` of a text runs over, which warns where the value is nothing it runs over.
    Iterable,
    /// A value a `yield` gives by reference that no reference holds, after PHP's notice.
    Unreferenced,
    /// The reference the generator a loop by reference walks waits at, or null for what is no generator.
    Yielded,
    Function,
    Static,
    /// A method of the object, the first value.
    Object,
    New,
    /// A method `self::`, `static::` or `parent::` names.
    Scoped,
    /// The name `self::class` and the like give.
    ClassName,
    /// What a chain of entries and properties holds, the first value being what it starts at.
    Look,
    /// `$class::method()`, given the class, the method's name and the arguments.
    Computed,
    /// A `static` variable's value, given its key, or null before a call gave it one.
    StaticFound,
    /// Keeps the value a `static` variable starts with, given its key and the value.
    StaticKeep,
    /// PHP's `clone`.
    Clone,
    /// A `match` none of whose arms holds the subject.
    Unhandled,
    /// The first value without the entry the others lead to.
    Unset,
    /// The first value, an exception made at the file and line the others give.
    Sited,
    /// Starts `@`.
    Silence,
    /// PHP's `exit`.
    Exit,
    /// Says how many arguments the call that follows gives, and those past the parameters.
    GiveArguments,
    /// Says it for a call by name.
    GiveNamedArguments,
    /// Says it for a call that spreads an array.
    GiveSpreadArguments,
    /// What the call of the running function gave.
    TakeArguments,
    /// PHP's `func_num_args`.
    CountArguments,
    /// PHP's `func_get_args`.
    AllArguments,
    /// PHP's `func_get_arg`.
    ArgumentAt,
    /// Has a new object run its `__destruct` as it ends.
    Arm,
    /// Ends the `@` that gave the first value.
    Unsilence,
    /// What the first value, taken as something to call, gives for the others.
    Value,
    /// The arguments of the array in the order of the parameters the signature names.
    Ordered,
}

struct Code {
    /// The class whose method this is, or nothing, which decides what its calls by name reach.
    class: Vec<u8>,
    instructions: Vec<Instruction>,
    /// Where each statement's instructions start, and the file and line it is written at.
    lines: Vec<(u32, u32, u32)>,
    /// The calls that leave defaults to their function, in the order of their instructions, each with how many
    /// arguments the source gives.
    gave: Vec<(u32, u16)>,
    /// The registers that are globals, each with the place of its name in the table of them.
    globals: Vec<(usize, Register)>,
    /// Where each parameter goes, and its type.
    parameters: Vec<(Slot, Type)>,
    returns: Option<Type>,
    values: usize,
    words: usize,
    /// Whether it holds a `yield`, so a call of it gives a generator.
    generator: bool,
    /// The name a trace lists it by, empty for a text's top-level code.
    listed: Vec<u8>,
    /// Whether it is a method of an object, which a method's first parameter is.
    instance: bool,
}

pub(crate) type Later = Box<dyn Fn(usize) -> Option<(usize, u32)>>;

struct Written {
    functions: Vec<Code>,
    /// Whether every function's words fit the narrow register window.
    narrow: bool,
    /// What the table of names knows each class by, for each declared in it.
    declared: Vec<Cell<u32>>,
    /// Declares a class written inside a block or a function, and gives its number and what the table of names
    /// knows it by.
    later: OnceCell<Later>,
    /// Each class's function for each method slot.
    methods: Vec<Vec<Option<u32>>>,
    /// Each class's objects that live as long as the program: an enum's cases, and the one that holds its statics.
    cases: Vec<Vec<Case>>,
    /// The `string`s the program writes, each held once.
    texts: Vec<Text>,
    /// Each array the program writes whose entries are all literals, which every run of its expression shares until one
    /// of them writes it.
    literals: Vec<Mixed>,
    /// The classes each `catch` of a text names.
    caught: Vec<Vec<u8>>,
    /// The variables each `eval`, `include` and `require` of a text shares with what it runs.
    scopes: Vec<write::Scope>,
}

/// One object of a class, which the first instruction that reads it makes.
struct Case {
    /// What each field starts as.
    fields: Vec<Mixed>,
    object: OnceCell<Mixed>,
}

/// An open `try`.
struct Handler {
    /// The frames below the function that holds it.
    depth: usize,
    at: usize,
    exception: Register,
}

/// What ends a program early.
#[derive(Clone, Copy)]
enum Fault {
    Overflow,
    DivideByZero,
    /// A `%` by zero, which PHP words apart from a division.
    ModuloByZero,
    /// An exception compiled code threw, which the runtime holds for the compiled code that runs this.
    Thrown,
    /// A `throw` of what compiled code cannot catch: no object, or one of a class the text declares.
    Uncatchable,
    /// The web request ran past its time or its memory, which no `catch` and no `finally` sees.
    Ended,
    /// Runs inside runs took the native stack they may take.
    Deep,
    /// A state no middle form the front writes reaches.
    Form,
    Output,
}

impl Fault {
    fn message(self) -> String {
        match self {
            Fault::Overflow => "OverflowException",
            Fault::DivideByZero | Fault::ModuloByZero => "DivideByZeroException",
            Fault::Thrown => "An exception left the text",
            Fault::Uncatchable => "A `throw` of an object no compiled `catch` can take yet",
            Fault::Ended => "Maximum execution time exceeded",
            Fault::Deep => "Maximum call stack size reached. Infinite recursion?",
            Fault::Form => "An instruction met a value of another type",
            Fault::Output => "The output can't be written",
        }
        .to_owned()
    }
}

/// Where a caller goes on, and where its callee's value goes.
struct Frame {
    function: usize,
    at: usize,
    words: usize,
    values: usize,
    to: Slot,
}

thread_local! {
    /// The construct that runs the text about to start, as a trace lists it.
    static ENTERED: Cell<&'static [u8]> = const { Cell::new(b"") };
}

/// Says which construct runs the next text.
pub(crate) fn enters(construct: &'static [u8]) {
    ENTERED.set(construct);
}

/// What of a run outlives the turns a failure in the runtime leaves, so that a `try` it holds open can take it.
#[derive(Default)]
struct Kept {
    /// The callers of the running function.
    frames: Vec<Frame>,
    tries: Vec<Handler>,
    /// What the runtime failed with, until the run throws it.
    failed: Option<String>,
}

/// Notes in the run where its turns stood when a panic leaves them.
struct Leaving<'run>(&'run Stand);

impl Drop for Leaving<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            // SAFETY: it is declared after the pointer it reads, so it is dropped while that still lives.
            if let Some(&next) = unsafe { self.0.next.get().as_ref() } {
                self.0.stopped.set(next);
            }
        }
    }
}

/// Gives back the globals of each frame an exception leaves, and gives the `try` that takes it, where one is open. The
/// run stands in that one's frame from then.
fn taken(
    written: &Written,
    (function, base, value_base): &mut (usize, usize, usize),
    frames: &mut Vec<Frame>,
    tries: &mut Vec<Handler>,
    values: &mut [Mixed],
) -> Option<Handler> {
    let kept = tries.last().map_or(0, |handler| handler.depth);
    let catches = !tries.is_empty();
    let running = (*function, *value_base);
    let left = frames.iter().skip(kept).map(|frame| (frame.function, frame.values));
    for (function, first) in std::iter::once(running).chain(left) {
        if let Some(code) = written.functions.get(function)
            && !code.globals.is_empty()
            && let Some(registers) = values.get_mut(first..)
        {
            publish(&code.globals, function, registers, NONE, !catches);
        }
    }
    let handler = tries.pop()?;
    if let Some(frame) = frames.get(handler.depth) {
        (*function, *base, *value_base) = (frame.function, frame.words, frame.values);
        frames.truncate(handler.depth);
    }

    Some(handler)
}

/// Where a run stands, which a trace taken while it calls out reads.
struct Stand {
    written: Rc<Written>,
    /// What the run's top-level code is listed as.
    entered: &'static [u8],
    function: Cell<usize>,
    /// Points at the run's pointer to the instruction after the one being run. A pointer to it, so the run writes it
    /// to memory only before what may read it, and not at each instruction.
    next: Cell<*const *const Instruction>,
    /// Where the running function's registers start in the two files, and their first ones.
    bases: Cell<(usize, usize)>,
    words: Cell<*const i64>,
    values: Cell<*const Mixed>,
    /// The callers of the running function.
    frames: Cell<*const Vec<Frame>>,
    /// The instruction after the one a panic left the run at.
    stopped: Cell<*const Instruction>,
    /// How many arguments the call that started the run gave, and those past its function's parameters.
    given: usize,
    /// The parameters a call by names gave nothing, a bit for each place.
    gaps: u64,
    extra: OnceCell<Vec<Mixed>>,
}

impl Interpreted for Stand {
    fn running(&self, into: &mut Vec<Running>) {
        // SAFETY: the run sets it as it starts, and waits in a call while a trace is taken.
        let Some(frames) = (unsafe { self.frames.get().as_ref() }) else {
            return;
        };
        let (base, value_base) = self.bases.get();
        // SAFETY: as the callers below, the run's own place lives as long as the run.
        let Some(&next) = (unsafe { self.next.get().as_ref() }) else {
            return;
        };
        let Some(code) = self.written.functions.get(self.function.get()) else {
            return;
        };
        // A run not yet at its first instruction holds no pointer.
        let at = if next.is_null() {
            0
        } else {
            // SAFETY: the pointer is into the running function's instructions, or one past them.
            unsafe { next.offset_from_unsigned(code.instructions.as_ptr()) }
        };
        let current = (self.function.get(), at, base, value_base);
        let callers = frames.iter().rev().map(|held| (held.function, held.at, held.words, held.values));
        for (depth, (function, at, words, values)) in std::iter::once(current).chain(callers).enumerate() {
            let Some(code) = self.written.functions.get(function) else {
                continue;
            };
            let Some((file, line)) = line_of(&self.written, code, at) else {
                continue;
            };
            // SAFETY: each frame's registers start this far before the running one's, in the same file.
            let words = unsafe { self.words.get().sub(base - words) };
            // SAFETY: as above.
            let values = unsafe { self.values.get().sub(value_base - values) };
            let mut object = Mixed::Null;
            let mut arguments = Array::new();
            let closure = code.class.starts_with(b"Closure@");
            for (position, &(slot, kind)) in code.parameters.iter().enumerate() {
                let at = usize::from(slot.at);
                // A parameter is a register of its function's window.
                let word = || {
                    // SAFETY: as above.
                    let held = unsafe { &*words.wrapping_add(at) };
                    *held
                };
                let value = || {
                    // SAFETY: as above.
                    let held = unsafe { &*values.wrapping_add(at) };
                    held.clone()
                };
                let held = match kind {
                    Type::Int => Mixed::Int(word()),
                    Type::Float => Mixed::Float(float(word())),
                    Type::Bool => Mixed::Bool(word() != 0),
                    _ => value(),
                };
                // A closure's first parameter is the closure itself.
                if position == 0 && closure {
                    continue;
                }
                if position == 0 && code.instance {
                    object = held;
                } else {
                    arguments.push(held);
                }
            }
            // A trace lists what the call gave, so no default it left to the function. The call is the run's own, or
            // the one the caller's frame stands at.
            let given = match frames.len().checked_sub(depth + 1).and_then(|at| frames.get(at)) {
                Some(caller) => self.written.functions.get(caller.function).and_then(|code| {
                    let call = u32::try_from(caller.at.checked_sub(1)?).ok()?;
                    let found = code.gave.binary_search_by_key(&call, |&(at, _)| at).ok()?;

                    Some(usize::from(code.gave.get(found)?.1))
                }),
                None => Some(self.given.saturating_sub(usize::from(closure || code.instance))),
            };
            if let Some(given) = given {
                let mut passed = Array::new();
                for (_, value) in arguments.iter().take(given) {
                    passed.push(value);
                }
                if depth == frames.len() {
                    for value in self.extra.get().into_iter().flatten() {
                        passed.push(value.clone());
                    }
                }
                arguments = passed;
            }
            let (name, kept) = match code.listed.as_slice() {
                b"" => (self.entered.to_vec(), None),
                listed => (listed.to_vec(), Some((object, arguments))),
            };
            let file = file.to_vec().into();
            into.push(Running { name: name.into(), file, line: u64::from(line), instance: code.instance, kept });
        }
    }
}

/// The file and line of the statement the instruction before `after` is of.
fn line_of<'written>(written: &'written Written, code: &Code, after: usize) -> Option<(&'written Text, u32)> {
    let starts = code.lines.partition_point(|&(start, ..)| (start as usize) < after);
    let &(_, file, line) = starts.checked_sub(1).and_then(|at| code.lines.get(at))?;

    Some((written.texts.get(file as usize)?, line))
}

/// Runs a function, with the registers of `scope` as its caller holds them, which `scope` holds afterwards as the
/// function left them.
fn execute(
    written: &Rc<Written>,
    main: usize,
    arguments: Vec<Mixed>,
    scope: &mut [(Register, Mixed)],
    // The class and the object of the code that runs a text.
    runs: (&[u8], &Mixed),
    output: &mut impl Write,
) -> Result<Mixed, Fault> {
    let code = written.functions.get(main).ok_or(Fault::Form)?;
    if code.generator {
        return Ok(generator::made(written, main, arguments, names::take_gaps()));
    }
    let mut values = vec![Mixed::Null; code.values];
    for (register, value) in scope.iter() {
        *values.get_mut(usize::from(*register)).ok_or(Fault::Form)? = value.clone();
    }
    let mut words = vec![0i64; code.words];
    let returned = run_frames(written, main, arguments, &mut values, &mut words, None, runs, output);
    for (register, value) in scope {
        *value =
            values.get_mut(usize::from(*register)).map_or(Mixed::Null, |held| std::mem::replace(held, Mixed::Null));
    }

    returned
}

/// How much stack the runs inside one another may take from the heap, past which the recursion is taken to be endless,
/// as PHP's `zend.max_allowed_stack_size` does.
const MOST_STACK: usize = 384 << 20;

/// The stack taken from the heap at once, and what is left of it when the next is taken.
const SEGMENT: usize = 8 << 20;
const LEFT: usize = 512 << 10;

/// The runs that stay on the thread's own stack, which the smallest thread here holds.
const ON_THE_THREAD: u32 = 16;

thread_local! {
    static NESTED: Cell<u32> = const { Cell::new(0) };
    static TAKEN: Cell<usize> = const { Cell::new(0) };
}

/// One run inside the ones that go on. A call keeps its frame on the heap, but a run inside a run, as a callback, a
/// magic method, a generator and an included file start, takes native stack.
struct Nesting;

impl Nesting {
    fn enter() -> Self {
        NESTED.set(NESTED.get() + 1);

        Self
    }

    /// Runs on more stack from the heap once the thread's own runs short, or gives nothing where the runs have taken
    /// all they may.
    fn on_enough_stack<T>(&self, run: impl FnOnce() -> T) -> Option<T> {
        if NESTED.get() <= ON_THE_THREAD || stacker::remaining_stack().is_some_and(|left| left >= LEFT) {
            return Some(run());
        }
        let taken = TAKEN.get();
        if taken >= MOST_STACK {
            return None;
        }
        TAKEN.set(taken + SEGMENT);
        let returned = stacker::grow(SEGMENT, run);
        TAKEN.set(taken);

        Some(returned)
    }
}

impl Drop for Nesting {
    fn drop(&mut self) {
        NESTED.set(NESTED.get() - 1);
    }
}

/// The exception with the file and line of the statement being run, unless it says where it was made. `after` is the
/// place of the instruction that follows the one that threw.
#[cold]
#[inline(never)]
fn placed(exception: Mixed, written: &Written, code: &Code, after: usize) -> Mixed {
    let throwable = names::is_a(&exception, b"Exception") || names::is_a(&exception, b"Error");
    if !throwable || compiled::int(&names::invoke_method(b"getLine", vec![exception.clone()], b"")) != 0 {
        return exception;
    }
    let Some((file, line)) = line_of(written, code, after) else {
        return exception;
    };

    names::sited(exception, Mixed::String(file.clone()), Mixed::Int(i64::from(line)))
}

/// Whether the function's frame holds its globals. The script's top level holds them only where no function's variables
/// run it, and `$GLOBALS` is the script's wherever it is read.
fn holds_globals(globals: &[(usize, Register)], function: usize) -> bool {
    function != 0 || !statics::runs_in_function() || globals.first().is_some_and(|&(place, _)| place == statics::ALL)
}

/// Gives each global the frame has back to its table. The value a frame that goes on reads is `kept`.
#[cold]
#[inline(never)]
fn publish(globals: &[(usize, Register)], function: usize, values: &mut [Mixed], kept: Register, leaving: bool) {
    if !holds_globals(globals, function) {
        return;
    }
    for &(place, register) in globals {
        if let Some(held) = values.get_mut(usize::from(register)) {
            let copied = leaving || register == kept;
            statics::give_back(place, || if copied { held.clone() } else { std::mem::replace(held, Mixed::Null) });
        }
    }
}

#[cold]
#[inline(never)]
fn load(globals: &[(usize, Register)], function: usize, values: &mut [Mixed]) {
    if !holds_globals(globals, function) {
        return;
    }
    for &(place, register) in globals {
        if let Some(mut value) = statics::borrow(place)
            && let Some(held) = values.get_mut(usize::from(register))
        {
            // An unset global keeps its place in the table, and has none in the array.
            if place == statics::ALL
                && let Mixed::Array(all) = &mut value
            {
                let unset: Vec<_> = all.iter().filter(|(_, held)| is_unset(held)).map(|(key, _)| key).collect();
                for key in unset {
                    all.remove(&key);
                }
            }
            *held = value;
        }
    }
}

const TO_TEXT: &[u8] = b"__toString";

/// What the runtime's operator of the number gives two `int`s, or nothing where it has more to do, as for a division
/// or a result no `int` holds.
#[inline(always)]
fn of_ints(operator: u8, one: i64, two: i64) -> Option<Mixed> {
    Some(match operator {
        0 => Mixed::Int(one.checked_add(two)?),
        1 => Mixed::Int(one.checked_sub(two)?),
        2 => Mixed::Int(one.checked_mul(two)?),
        // None for a divisor of 0, which the operator throws for.
        4 => Mixed::Int(one.checked_rem(two)?),
        5 | 7 => Mixed::Bool(one == two),
        6 | 8 => Mixed::Bool(one != two),
        9 => Mixed::Bool(one < two),
        10 => Mixed::Bool(one <= two),
        11 => Mixed::Bool(one > two),
        12 => Mixed::Bool(one >= two),
        _ => return None,
    })
}

/// The variables a text holds: the ones its code never names, then each named one that is set.
fn variables_of(held: &write::Scope, values: &[Mixed]) -> Array {
    let value = |register: Register| values.get(usize::from(register)).filter(|value| !is_unset(value));
    let rest = held.iter().find(|(name, _)| &**name == REST).and_then(|&(_, register)| value(register));
    let mut variables = match rest {
        Some(Mixed::Array(rest)) => rest.clone(),
        _ => Array::new(),
    };
    for (name, register) in held.iter().filter(|(name, _)| &**name != REST) {
        if let Some(value) = value(*register) {
            variables.insert(Key::Text(name.clone()), value.clone());
        }
    }

    variables
}

fn run_frames(
    written: &Rc<Written>,
    main: usize,
    arguments: Vec<Mixed>,
    values: &mut Vec<Mixed>,
    words: &mut Vec<i64>,
    suspension: Option<&mut generator::Suspension>,
    runs: (&[u8], &Mixed),
    output: &mut impl Write,
) -> Result<Mixed, Fault> {
    let nesting = Nesting::enter();
    let stand = Stand {
        written: Rc::clone(written),
        entered: ENTERED.replace(b""),
        function: Cell::new(main),
        next: Cell::new(std::ptr::null()),
        bases: Cell::new((0, 0)),
        words: Cell::new(std::ptr::null()),
        values: Cell::new(std::ptr::null()),
        frames: Cell::new(std::ptr::null()),
        stopped: Cell::new(std::ptr::null()),
        given: arguments.len(),
        gaps: suspension.as_ref().map_or_else(names::take_gaps, |held| held.gaps),
        extra: OnceCell::new(),
    };

    let turns = if written.narrow { turns::<NARROW> } else { turns::<WIDE> };
    let mut kept = Kept::default();
    let mut arguments = arguments;
    let mut suspension = suspension;
    let turned = nesting.on_enough_stack(|| {
        interpreting(&stand, || {
            loop {
                let ran = catch_unwind(AssertUnwindSafe(|| {
                    let arguments = std::mem::take(&mut arguments);
                    let suspension = suspension.as_deref_mut();
                    turns(&stand, main, arguments, values, words, suspension, runs, &mut kept, output)
                }));
                match ran {
                    Ok(ran) => break ran,
                    // A `try` of this run takes it, so the run goes on to throw it.
                    Err(failure) if !kept.tries.is_empty() => kept.failed = Some(eval::why(failure.as_ref())),
                    Err(failure) => resume_unwind(failure),
                }
            }
        })
    });

    turned.unwrap_or(Err(Fault::Deep))
}

fn turns<const WINDOW: usize>(
    stand: &Stand,
    main: usize,
    arguments: Vec<Mixed>,
    values: &mut Vec<Mixed>,
    words: &mut Vec<i64>,
    // What a generator's function takes and leaves, which only the first function's `yield` uses.
    mut suspension: Option<&mut generator::Suspension>,
    // The class the first function's code is in, when it is a text a method runs, and that method's object.
    (class, this): (&[u8], &Mixed),
    kept: &mut Kept,
    output: &mut impl Write,
) -> Result<Mixed, Fault> {
    let written = &stand.written;
    let mut function = main;
    let mut code = written.functions.get(function).ok_or(Fault::Form)?;
    // Where the next function, or one come back to, goes on.
    let mut at = 0;
    let mut next: *const Instruction = std::ptr::null();
    stand.next.set(&raw const next);
    let _leaving = Leaving(stand);
    let (mut base, mut value_base) = (0, 0);
    let Kept { frames, tries, failed } = kept;
    let failed = failed.take();
    // The exception a `try` takes, which its register holds once the window is that function's again.
    let mut held: Option<(Register, Mixed)> = None;
    let returns = code.returns;
    let mut arguments = arguments.into_iter();
    // A generator that goes on holds its parameters in its registers already.
    // So does one whose turns a failure left.
    let started = failed.is_some() || suspension.as_ref().is_some_and(|held| held.at > 0);
    let parameters = if started { &[] } else { code.parameters.as_slice() };
    for &(slot, kind) in parameters {
        let given = arguments.next().unwrap_or(Mixed::Null);
        let at = usize::from(slot.at);
        match kind {
            Type::Int => *words.get_mut(at).ok_or(Fault::Form)? = compiled::int(&given),
            Type::Float => *words.get_mut(at).ok_or(Fault::Form)? = bits(compiled::float_of(&given)),
            Type::Bool => *words.get_mut(at).ok_or(Fault::Form)? = i64::from(given.to_bool()),
            _ => *values.get_mut(at).ok_or(Fault::Form)? = given,
        }
    }
    if arguments.len() > 0 {
        let _ = stand.extra.set(arguments.by_ref().collect());
    }
    if let Some(resumed) = suspension.as_deref_mut()
        && failed.is_none()
    {
        at = resumed.at;
        let open = resumed.tries.drain(..);
        tries.extend(open.map(|(at, exception)| Handler { depth: 0, at, exception }));
        // What is thrown into a `yield from` goes to the generator it walks.
        let delegating = matches!(
            code.instructions.get(at),
            Some(&Instruction::YieldFrom { from, .. })
                if values.get(usize::from(from)).is_some_and(generator::is_in)
        );
        if let Some(exception) = resumed.thrown.take_if(|_| !delegating) {
            let Some(handler) = tries.pop() else {
                return Err(if names::throw(exception) { Fault::Thrown } else { Fault::Uncatchable });
            };
            at = handler.at;
            held = Some((handler.exception, exception));
        }
    }
    let mut line = Vec::new();
    stand.frames.set(&raw const *frames);
    if let Some(why) = failed {
        function = stand.function.get();
        code = written.functions.get(function).ok_or(Fault::Form)?;
        (base, value_base) = stand.bases.get();
        // SAFETY: the run stopped in this function's instructions, or one past them.
        at = unsafe { stand.stopped.get().offset_from_unsigned(code.instructions.as_ptr()) };
        // The error's trace is taken where the run stopped.
        let stopped = stand.stopped.get();
        stand.next.set(&raw const stopped);
        stand.words.set(words.get(base..).ok_or(Fault::Form)?.as_ptr());
        stand.values.set(values.get(value_base..).ok_or(Fault::Form)?.as_ptr());
        let raised = eval::raise_failure(&why);
        stand.next.set(&raw const next);
        if !raised {
            resume_unwind(Box::new(why));
        }
        if ending::exiting() {
            return Err(Fault::Ended);
        }
        let exception = placed(names::thrown().ok_or(Fault::Thrown)?, written, code, at);
        let mut stands = (function, base, value_base);
        let handler = taken(written, &mut stands, frames, tries, values).ok_or(Fault::Form)?;
        (function, base, value_base) = stands;
        code = written.functions.get(function).ok_or(Fault::Form)?;
        at = handler.at;
        held = Some((handler.exception, exception));
    }
    'functions: loop {
        if words.len() < base + WINDOW {
            // The pages a new allocation never writes take no memory, which growing by `resize` would.
            let mut wider = vec![0i64; (base + WINDOW).max(words.len() * 2)];
            let used = words.len().min(base + code.words);
            wider.get_mut(..used).ok_or(Fault::Form)?.copy_from_slice(words.get(..used).ok_or(Fault::Form)?);
            *words = wider;
        }
        let w: &mut [i64; WINDOW] = words.get_mut(base..).and_then(<[i64]>::first_chunk_mut).ok_or(Fault::Form)?;
        let v = values.get_mut(value_base..).ok_or(Fault::Form)?;
        stand.function.set(function);
        // Set with the function, since a trace reads the one in the other.
        next = code.instructions.as_ptr().wrapping_add(at);
        stand.bases.set((base, value_base));
        stand.words.set(w.as_ptr());
        stand.values.set(v.as_ptr());
        if let Some((register, exception)) = held.take() {
            *v.get_mut(usize::from(register)).ok_or(Fault::Form)? = exception;
        }
        // A frame a call or a throw comes back to takes its globals again. One that starts takes them at its `Load`.
        if at > 0 && !code.globals.is_empty() {
            load(&code.globals, function, v);
        }
        let instructions = code.instructions.as_slice();
        // Runs one function's instructions until it calls another or returns.
        loop {
            // SAFETY: `check_targets` proved that no jump leaves the function and that its last instruction returns,
            // and every other place a run goes on from is one it reached.
            let instruction = unsafe { &*next };
            next = next.wrapping_add(1);
            // The number of the instruction after the one being run.
            macro_rules! here {
                () => {
                    // SAFETY: `next` points into these instructions, or one past them.
                    unsafe { next.offset_from_unsigned(instructions.as_ptr()) }
                };
            }
            macro_rules! go {
                ($to:expr) => {
                    next = instructions.as_ptr().wrapping_add($to)
                };
            }
            macro_rules! word {
                ($register:expr) => {
                    w[$register as usize & (WINDOW - 1)]
                };
            }
            macro_rules! value {
                ($register:expr) => {
                    v[$register as usize]
                };
            }
            macro_rules! enter {
                ($callee:expr, $first:expr, $first_value:expr, $to:expr) => {{
                    let entered = written.functions.get($callee as usize).ok_or(Fault::Form)?;
                    if entered.generator {
                        let (first, first_value) = ($first as usize, $first_value as usize);
                        let arguments = entered.parameters.iter().map(|&(slot, kind)| {
                            let at = usize::from(slot.at);
                            match kind {
                                Type::Int => Mixed::Int(w[first + at]),
                                Type::Float => Mixed::Float(float(w[first + at])),
                                Type::Bool => Mixed::Bool(w[first + at] != 0),
                                _ => v[first_value + at].clone(),
                            }
                        });
                        let arguments = arguments.collect();
                        v[$to.at as usize] = generator::made(written, $callee as usize, arguments, 0);
                        continue;
                    }
                    if ending::asked() {
                        return Err(Fault::Ended);
                    }
                    frames.push(Frame { function, at: here!(), words: base, values: value_base, to: $to });
                    function = $callee as usize;
                    code = written.functions.get(function).ok_or(Fault::Form)?;
                    at = 0;
                    base += $first as usize;
                    value_base += $first_value as usize;
                    if values.len() < value_base + code.values {
                        values.resize(value_base + code.values, Mixed::Null);
                    }
                    break;
                }};
            }
            macro_rules! throw {
                ($exception:expr) => {{
                    let exception: Mixed = placed($exception, written, code, here!());
                    let mut stands = (function, base, value_base);
                    let Some(handler) = taken(written, &mut stands, frames, tries, values) else {
                        let thrown = names::throw(exception);
                        return Err(if thrown { Fault::Thrown } else { Fault::Uncatchable });
                    };
                    (function, base, value_base) = stands;
                    code = written.functions.get(function).ok_or(Fault::Form)?;
                    at = handler.at;
                    held = Some((handler.exception, exception));
                    continue 'functions;
                }};
            }
            // What a call the runtime runs gives, unless it threw.
            macro_rules! called {
                ($result:expr) => {{
                    let returned = $result;
                    if throw::throwing() {
                        // What ends the request is no exception a `catch` or a `finally` takes.
                        if ending::exiting() {
                            return Err(Fault::Ended);
                        }
                        // It is taken here, so a call a `finally` makes sees none on its way out.
                        if let Some(exception) = names::thrown() {
                            // With no `try` open it stays on its way out, as it is.
                            if tries.is_empty() {
                                names::rethrow(placed(exception, written, code, here!()));
                                return Err(Fault::Thrown);
                            }
                            throw!(exception);
                        }
                    }
                    returned
                }};
            }
            // `isset` of an entry, which an object answers itself.
            macro_rules! is_set {
                ($array:ident, $key:ident) => {
                    match object_entries(&value!($array)) {
                        Some(held) => {
                            let passed = vec![held, value!($key).clone()];
                            called!(names::invoke_method(b"offsetExists", passed, b"")).to_bool()
                        }
                        None => isset(&value!($array), &value!($key))?,
                    }
                };
            }
            // Leaves the generator's function here, to go on at `$resume`.
            macro_rules! pause {
                ($key:expr, $value:expr, $into:expr, $resume:expr, $delegated:expr, $dropped:expr) => {{
                    if !frames.is_empty() {
                        return Err(Fault::Form);
                    }
                    let paused = suspension.as_deref_mut().ok_or(Fault::Form)?;
                    paused.at = $resume;
                    paused.tries = tries.iter().map(|handler| (handler.at, handler.exception)).collect();
                    paused.paused = Some(generator::Paused {
                        key: $key,
                        value: $value,
                        into: $into,
                        delegated: $delegated,
                        dropped: $dropped,
                    });
                    return Ok(Mixed::Null);
                }};
            }
            // What running a generator gives, unless it threw.
            macro_rules! ran {
                ($result:expr) => {
                    match $result {
                        Ok(value) => value,
                        Err(Fault::Thrown) => {
                            called!(());
                            return Err(Fault::Thrown);
                        }
                        Err(fault) => return Err(fault),
                    }
                };
            }
            // PHP throws an error for a zero divisor, where the program has its class compiled.
            macro_rules! divided {
                ($result:expr) => {
                    match $result {
                        Ok(value) => value,
                        Err(fault) => {
                            let message = match fault {
                                Fault::DivideByZero => "Division by zero",
                                Fault::ModuloByZero => "Modulo by zero",
                                _ => return Err(fault),
                            };
                            let Some(error) = names::made(b"DivisionByZeroError", message) else {
                                return Err(fault);
                            };
                            throw!(error);
                        }
                    }
                };
            }
            macro_rules! jump_unless {
                ($holds:expr, $to:expr) => {{
                    // A branch the processor predicts, so the next instruction waits for no comparison.
                    let holds: bool = $holds;
                    if !holds {
                        std::hint::cold_path();
                        go!($to as usize);
                    }
                }};
            }
            // The words and `int`s after a jump back are run where the next instruction and the window stay in
            // registers.
            macro_rules! on_words {
                () => {{
                    let (reached, ran) = words::run::<WINDOW>(instructions, next, w, v);
                    next = reached;
                    if let Err(fault) = ran {
                        divided!(Err::<(), Fault>(fault));
                    }
                }};
            }
            macro_rules! loop_if {
                ($holds:expr, $to:expr) => {{
                    let holds: bool = $holds;
                    if holds {
                        if ending::asked() {
                            return Err(Fault::Ended);
                        }
                        go!($to as usize);
                        on_words!();
                    }
                }};
            }
            match *instruction {
                Instruction::Constant { to, word } => words::constant(w, to, word),
                Instruction::Text { to, text } => {
                    value!(to) = Mixed::String(written.texts[text as usize].clone());
                }
                Instruction::Copy { to, from } => words::copy(w, to, from),
                Instruction::CopyValue { to, from } => value!(to) = value!(from).clone(),
                Instruction::Add { to, left, right } => divided!(words::add(w, to, left, right)),
                Instruction::Subtract { to, left, right } => divided!(words::subtract(w, to, left, right)),
                Instruction::Multiply { to, left, right } => divided!(words::multiply(w, to, left, right)),
                Instruction::Remainder { to, left, right } => divided!(words::remainder(w, to, left, right)),
                Instruction::AddImmediate { to, left, right } => divided!(words::add_immediate(w, to, left, right)),
                Instruction::SubtractImmediate { to, left, right } => {
                    divided!(words::subtract_immediate(w, to, left, right))
                }
                Instruction::SubtractFromImmediate { to, left, right } => {
                    divided!(words::subtract_from_immediate(w, to, left, right))
                }
                Instruction::LoopIfLess { left, right, to } => loop_if!(words::less(w, left, right), to),
                Instruction::LoopIfLessOrEqual { left, right, to } => {
                    loop_if!(words::less_or_equal(w, left, right), to)
                }
                Instruction::LoopIfLessImmediate { left, right, to } => {
                    loop_if!(words::less_immediate(w, left, right), to)
                }
                Instruction::LoopIfLessOrEqualImmediate { left, right, to } => {
                    loop_if!(words::less_or_equal_immediate(w, left, right), to)
                }
                Instruction::MultiplyImmediate { to, left, right } => {
                    divided!(words::multiply_immediate(w, to, left, right))
                }
                Instruction::RemainderImmediate { to, left, right } => words::remainder_immediate(w, to, left, right),
                Instruction::Operate { operator, to, left, right } => {
                    value!(to) = called!(ran!(operators::operate(operator, &value!(left), &value!(right))));
                }
                Instruction::BitNot { to, from } => value!(to) = ran!(operators::not(&value!(from))),
                Instruction::Int { operator, to, left, right } => {
                    divided!(words::of_two_ints(w, operator, to, left, right))
                }
                Instruction::Float { operator, to, left, right } => {
                    divided!(words::float_of_two(w, operator, to, left, right))
                }
                Instruction::Unary { operator, to, from } => divided!(words::of_one(w, operator, to, from)),
                Instruction::ToFloat { to, from } => words::to_float(w, to, from),
                Instruction::ToInt { to, from } => words::to_int(w, to, from),
                Instruction::Jump { to } => {
                    words::back(to, here!())?;
                    go!(to as usize);
                }
                Instruction::JumpIfZero { value, to } => jump_unless!(!words::zero(w, value), to),
                Instruction::JumpIfNotZero { value, to } => jump_unless!(words::zero(w, value), to),
                Instruction::JumpUnlessEqual { left, right, to } => jump_unless!(words::equal(w, left, right), to),
                Instruction::JumpUnlessNotEqual { left, right, to } => {
                    jump_unless!(words::not_equal(w, left, right), to)
                }
                Instruction::JumpUnlessLess { left, right, to } => jump_unless!(words::less(w, left, right), to),
                Instruction::JumpUnlessLessOrEqual { left, right, to } => {
                    jump_unless!(words::less_or_equal(w, left, right), to)
                }
                Instruction::JumpUnlessEqualImmediate { left, right, to } => {
                    jump_unless!(words::equal_immediate(w, left, right), to)
                }
                Instruction::JumpUnlessNotEqualImmediate { left, right, to } => {
                    jump_unless!(words::not_equal_immediate(w, left, right), to)
                }
                Instruction::JumpUnlessLessImmediate { left, right, to } => {
                    jump_unless!(words::less_immediate(w, left, right), to)
                }
                Instruction::JumpUnlessLessOrEqualImmediate { left, right, to } => {
                    jump_unless!(words::less_or_equal_immediate(w, left, right), to)
                }
                Instruction::JumpUnlessGreaterImmediate { left, right, to } => {
                    jump_unless!(words::greater_immediate(w, left, right), to)
                }
                Instruction::JumpUnlessGreaterOrEqualImmediate { left, right, to } => {
                    jump_unless!(words::greater_or_equal_immediate(w, left, right), to)
                }
                Instruction::JumpUnlessFloatLess { left, right, to } => {
                    jump_unless!(words::float_less(w, left, right), to)
                }
                Instruction::JumpUnlessFloatLessOrEqual { left, right, to } => {
                    jump_unless!(words::float_less_or_equal(w, left, right), to)
                }
                Instruction::Call { function: callee, words: first, values: first_value, to } => {
                    enter!(callee, first, first_value, to);
                }
                Instruction::Invoke { slot, object, words: first, values: first_value, to } => {
                    let class = object_of(&value!(object))?.class().ok_or(Fault::Form)?;
                    let held = written.methods.get(class as usize).and_then(|methods| methods.get(usize::from(slot)));
                    let callee = held.copied().flatten().ok_or(Fault::Form)?;
                    enter!(callee, first, first_value, to);
                }
                Instruction::New { to, class, fields } => {
                    let declared = written.declared.get(class as usize).map_or(u32::MAX, Cell::get);
                    value!(to) = Mixed::Object(Reference::instance(class, declared, usize::from(fields)));
                }
                Instruction::Case { to, class, case } => {
                    let held = written.cases.get(class as usize).and_then(|cases| cases.get(case as usize));
                    let held = held.ok_or(Fault::Form)?;
                    let object = held.object.get_or_init(|| {
                        let declared = written.declared.get(class as usize).map_or(u32::MAX, Cell::get);
                        let object = Reference::instance(class, declared, held.fields.len());
                        for (at, value) in held.fields.iter().enumerate() {
                            // The object has a field for each value.
                            let _ = object.set_field(at, value.clone());
                        }

                        Mixed::Object(object)
                    });
                    value!(to) = object.clone();
                }
                Instruction::Field { to, object, at: field } => {
                    let found = object_of(&value!(object))?.field(usize::from(field)).ok_or(Fault::Form)?;
                    value!(to) = found;
                }
                Instruction::Unwrite { object, at: field } => {
                    object_of(&value!(object))?.unwrite_field(usize::from(field)).ok_or(Fault::Form)?;
                }
                Instruction::LeftOut { to, local, position } => {
                    // Only the first frame's function is called by name, so a call inside gives every parameter.
                    let left = frames.is_empty()
                        && (usize::from(local) >= stand.given || position < 64 && stand.gaps & (1 << position) != 0);
                    word!(to) = i64::from(left);
                }
                Instruction::SpreadGet { to, array, at } => {
                    let found = match &value!(array) {
                        Mixed::Array(arguments) => arguments.get(&Key::Word(i64::from(at))),
                        _ => None,
                    };
                    value!(to) = found.unwrap_or(Mixed::Null);
                }
                Instruction::SpreadHas { to, array, at } => {
                    let found = match &value!(array) {
                        Mixed::Array(arguments) => arguments.get(&Key::Word(i64::from(at))),
                        _ => None,
                    };
                    word!(to) = i64::from(found.is_some());
                }
                Instruction::Written { to, object, at: field } => {
                    let written =
                        object_of(&value!(object))?.field_is_written(usize::from(field)).ok_or(Fault::Form)?;
                    word!(to) = i64::from(written);
                }
                Instruction::SetField { object, at: field, from } => {
                    let value = value!(from).clone();
                    object_of(&value!(object))?.set_field(usize::from(field), value).ok_or(Fault::Form)?;
                }
                Instruction::TakeField { to, object, at: field } => {
                    let object = object_of(&value!(object))?;
                    let found = object.field(usize::from(field)).ok_or(Fault::Form)?;
                    if matches!(found, Mixed::Array(_)) {
                        object.set_field(usize::from(field), Mixed::Null).ok_or(Fault::Form)?;
                    }
                    value!(to) = found;
                }
                Instruction::PutField { object, at: field, from } => {
                    let value = std::mem::replace(&mut value!(from), Mixed::Null);
                    // An object stays in its property, whose method may have given the property another.
                    if matches!(value, Mixed::Array(_)) {
                        object_of(&value!(object))?.set_field(usize::from(field), value).ok_or(Fault::Form)?;
                    }
                }
                Instruction::Remove { array, key } => match object_entries(&value!(array)) {
                    Some(held) => {
                        let passed = vec![held, value!(key).clone()];
                        called!(names::invoke_method(b"offsetUnset", passed, b""));
                    }
                    None => {
                        if !matches!(value!(array), Mixed::Null) && !is_unset(&value!(array)) {
                            let key = compiled::key(&value!(key));
                            array_mut(&mut value!(array))?.remove(&key);
                        }
                    }
                },
                Instruction::PropertyShare { to, object, name } => {
                    let name = written.texts.get(name as usize).ok_or(Fault::Form)?;
                    value!(to) = shared::of_property(&value!(object), name).ok_or(Fault::Form)?.into_value();
                }
                Instruction::CallNamed { to, name, by, first, count } => {
                    // The call takes its arguments, so no register holds an object past it.
                    let passed = &mut v[first as usize..][..count as usize];
                    let given: Vec<_> = passed.iter_mut().map(|held| std::mem::replace(held, Mixed::Null)).collect();
                    let texts = &written.texts[name as usize..];
                    let from = if frames.is_empty() && code.class.is_empty() { class } else { code.class.as_slice() };
                    // `self`, `static` and `parent` name a class by the code that runs.
                    let scoped = |word: &[u8], this: &Mixed| {
                        let named = match word {
                            b"self" => from.to_vec(),
                            b"static" => names::class_of(this, from),
                            b"parent" => names::parent_of(from),
                            _ => word.to_vec(),
                        };

                        (!named.is_empty()).then_some(named)
                    };
                    let returned = match (by, texts) {
                        (By::Scoped, [word, held, ..]) => match scoped(word, this) {
                            Some(class) => names::invoke_scoped(&class, held, this.clone(), given, from),
                            None => names::no_scope(word),
                        },
                        (By::ClassName, [word, ..]) if &**word == b"__class__" => {
                            let class = if from.is_empty() { Vec::new() } else { names::written(from) };
                            Mixed::String(Text::new(class))
                        }
                        (By::ClassName, [word, ..]) => match scoped(word, this) {
                            Some(class) => Mixed::String(Text::new(names::written(&class))),
                            None => names::no_scope(word),
                        },
                        (By::New, [class, ..]) => match scoped(class, this) {
                            Some(class) => names::invoke_new(&class, given),
                            None => names::no_scope(class),
                        },
                        (By::NewOf, _) => {
                            let mut given = given.into_iter();
                            let class = given.next().ok_or(Fault::Form)?;
                            names::class_to_make(&class)
                                .map_or(Mixed::Null, |class| names::invoke_new(&class, given.collect()))
                        }
                        (By::Clone, _) => match given.get(2).and_then(names::copied) {
                            Some(copy) => {
                                if names::has_method(&names::class_of(&copy, b""), b"__clone") {
                                    let method = [copy.clone(), Mixed::String(Text::new(b"__clone".to_vec()))];
                                    let mut callable = Array::new();
                                    for (at, part) in method.into_iter().enumerate() {
                                        callable.insert(Key::Word(at as i64), part);
                                    }
                                    let _ = names::call_value(&Mixed::Array(callable), Vec::new());
                                }
                                copy
                            }
                            None => {
                                if !names::raise(b"Error", "Trying to clone an uncloneable object") {
                                    return Err(Fault::Uncatchable);
                                }
                                Mixed::Null
                            }
                        },
                        (By::Unhandled, _) => {
                            let message = match given.first() {
                                Some(Mixed::Int(value)) => format!("Unhandled match case {value}"),
                                Some(Mixed::String(text)) => {
                                    format!("Unhandled match case '{}'", String::from_utf8_lossy(text))
                                }
                                _ => "Unhandled match case".to_owned(),
                            };
                            if !names::raise(b"UnhandledMatchError", &message) {
                                return Err(Fault::Uncatchable);
                            }
                            Mixed::Null
                        }
                        (By::Look, _) => {
                            let mut given = given.into_iter();
                            let base = given.next().unwrap_or(Mixed::Null);
                            names::look(base, &given.collect::<Vec<_>>(), from)
                        }
                        (
                            By::Property | By::Set | By::Isset | By::Remove | By::ToArray | By::ToObject | By::Iterable,
                            _,
                        ) => match (by, given.as_slice()) {
                            (By::Property, [held, Mixed::String(name), Mixed::String(file), Mixed::Int(line)]) => {
                                std_class::property(held, name, &AtomicUsize::new(0), file, || *line)
                            }
                            (By::Set, [held, Mixed::String(name), value]) => {
                                std_class::set_property(held, name, value.clone());
                                Mixed::Null
                            }
                            (By::Isset, [held, Mixed::String(name)]) => {
                                Mixed::Bool(std_class::isset(held, name, &AtomicUsize::new(0)))
                            }
                            (By::Remove, [held, Mixed::String(name)]) => {
                                std_class::unset(held, name, &[]);
                                Mixed::Null
                            }
                            (By::ToArray, [value]) => Mixed::Array(std_class::to_array(value)),
                            (By::ToObject, [value]) => std_class::to_object(value),
                            (By::Iterable, [value, Mixed::String(file), Mixed::Int(line)]) => {
                                std_class::iterable(value, file, *line)
                            }
                            _ => return Err(Fault::Form),
                        },
                        (By::Unreferenced, _) => {
                            let [value, Mixed::String(file), Mixed::Int(line)] = given.as_slice() else {
                                return Err(Fault::Form);
                            };
                            names::calling_at(file, *line, b"", b"", || {
                                names::notice("Only variable references should be yielded by reference");
                            });
                            value.clone()
                        }
                        (By::Yielded, _) => match given.as_slice() {
                            [Mixed::Object(walked), Mixed::String(file), Mixed::Int(line)]
                                if generator::is_one(walked) =>
                            {
                                match names::calling_at(file, *line, b"", b"", || generator::reference(walked)) {
                                    Ok(reference) => reference,
                                    Err(Fault::Thrown) => Mixed::Null,
                                    Err(fault) => return Err(fault),
                                }
                            }
                            _ => Mixed::Null,
                        },
                        (By::StdClass, _) => std_class::new(),
                        (By::Bind, _) => {
                            let [Mixed::Int(hash)] = given.as_slice() else {
                                return Err(Fault::Form);
                            };
                            names::bind_variant(hash.cast_unsigned());
                            Mixed::Null
                        }
                        (By::Declare, _) => {
                            let [Mixed::Int(at)] = given.as_slice() else {
                                return Err(Fault::Form);
                            };
                            let declare = written.later.get().ok_or(Fault::Form)?;
                            let at = usize::try_from(*at).map_err(|_| Fault::Form)?;
                            if let Some((class, identity)) = declare(at) {
                                written.declared.get(class).ok_or(Fault::Form)?.set(identity);
                            }
                            Mixed::Null
                        }
                        (By::Unpack, _) => {
                            given.iter().for_each(std_class::unpack);
                            Mixed::Null
                        }
                        (By::Row | By::RowFrom, [number, rest @ ..]) => {
                            let number = str::from_utf8(number).ok().and_then(|number| number.parse().ok());
                            let words: Vec<Words> = given.into_iter().map(Words::new).collect();
                            let number = number.ok_or(Fault::Form)?;
                            // SAFETY: the words hold one holder of each argument, which the call takes.
                            let called_row =
                                || unsafe { library::sharp_library_row(number, words.as_ptr(), words.len()) };
                            let answered = match (by, rest) {
                                (By::RowFrom, [class, called, ..]) => names::calling_from(class, called, called_row),
                                (By::RowFrom, _) => return Err(Fault::Form),
                                _ => called_row(),
                            };

                            // SAFETY: the call gives one holder of its result.
                            unsafe { answered.take() }
                        }
                        (By::Callable, _) => called!(callable::made(given, b"")),
                        (By::NewSpread, _) => match given.as_slice() {
                            [Mixed::String(class), Mixed::Array(arguments)] => {
                                names::invoke_new_spread(class, arguments)
                            }
                            _ => return Err(Fault::Form),
                        },
                        (By::Spread, [from, ..]) => match given.as_slice() {
                            [callee, Mixed::Array(arguments)] => names::call_spread(callee, arguments, from),
                            _ => return Err(Fault::Form),
                        },
                        (By::Ordered, [signature, ..]) => match given.first() {
                            Some(Mixed::Array(arguments)) => {
                                Mixed::Array(spread::ordered(signature, arguments).unwrap_or_default())
                            }
                            _ => return Err(Fault::Form),
                        },
                        (By::Ordered, _) => return Err(Fault::Form),
                        (By::Value, _) => {
                            let mut given = given.into_iter();
                            let callee = given.next().unwrap_or(Mixed::Null);
                            match names::call_from(&callee, given.collect(), from, from) {
                                Some(returned) => returned,
                                None if names::raise(b"Error", "Value not callable") => Mixed::Null,
                                None => return Err(Fault::Form),
                            }
                        }
                        (By::StaticFound, _) => {
                            let key = compiled::text(given.first().ok_or(Fault::Form)?);
                            statics::found(&key).map_or(Mixed::Null, Shared::into_value)
                        }
                        (By::StaticKeep, _) => {
                            let [key, held] = given.as_slice() else {
                                return Err(Fault::Form);
                            };
                            let held = Shared::of_value(held).ok_or(Fault::Form)?;
                            statics::keep(compiled::text(key).to_vec(), held);
                            Mixed::Null
                        }
                        (By::Computed, _) => {
                            let mut given = given.into_iter();
                            let mut callee = Array::new();
                            for (at, part) in (0..).zip(given.by_ref().take(2)) {
                                // A static method is called on the object's class, not on the object.
                                let part = match &part {
                                    Mixed::Object(_) => Mixed::String(Text::new(names::class_of(&part, b""))),
                                    _ => part,
                                };
                                callee.insert(Key::Word(at), part);
                            }
                            match names::call_value(&Mixed::Array(callee), given.collect()) {
                                Some(returned) => returned,
                                None if names::raise(b"Error", "Value not callable") => Mixed::Null,
                                None => return Err(Fault::Uncatchable),
                            }
                        }
                        (By::Unset, _) => {
                            let mut given = given.into_iter();
                            let base = given.next().unwrap_or(Mixed::Null);
                            names::unset_path(base, &given.collect::<Vec<_>>())
                        }
                        (By::Silence, _) => Mixed::Int(ini::silence()),
                        (By::Arm, _) => {
                            if let Some(Mixed::Object(object)) = given.first() {
                                sharp_runtime::destructors::arm(object);
                            }
                            Mixed::Null
                        }
                        (By::GiveArguments, _) => match given.as_slice() {
                            [Mixed::Int(count), Mixed::Array(past)] => {
                                Mixed::Bool(arguments::sharp_arguments_give(*count, lent(past)))
                            }
                            _ => return Err(Fault::Form),
                        },
                        (By::GiveNamedArguments, _) => match given.as_slice() {
                            [Mixed::Int(count)] => Mixed::Bool(arguments::sharp_arguments_give_named(*count)),
                            _ => return Err(Fault::Form),
                        },
                        (By::GiveSpreadArguments, _) => match given.as_slice() {
                            [Mixed::Array(spread), ordered, Mixed::Int(fixed), Mixed::Bool(variadic)] => {
                                let ordered = Words::new(ordered.clone());
                                // SAFETY: `ordered` is what `sharp_spread` gave, held until after the call.
                                let told = unsafe {
                                    arguments::sharp_arguments_give_spread(
                                        lent(spread),
                                        &raw const ordered,
                                        *fixed,
                                        *variadic,
                                    )
                                };
                                // SAFETY: the words hold the one holder `new` gave them.
                                drop(unsafe { ordered.take() });
                                Mixed::Bool(told)
                            }
                            _ => return Err(Fault::Form),
                        },
                        (By::TakeArguments, _) => match given.as_slice() {
                            [Mixed::Int(parameters)] => Mixed::Array(arguments::sharp_arguments_take(*parameters)),
                            _ => return Err(Fault::Form),
                        },
                        (By::CountArguments, _) => match given.as_slice() {
                            [Mixed::Array(told)] => Mixed::Int(arguments::sharp_arguments_count(lent(told))),
                            _ => return Err(Fault::Form),
                        },
                        (By::AllArguments, _) => match given.as_slice() {
                            [Mixed::Array(told), Mixed::Array(parameters)] => {
                                Mixed::Array(arguments::sharp_arguments_all(lent(told), lent(parameters)))
                            }
                            _ => return Err(Fault::Form),
                        },
                        (By::ArgumentAt, _) => match given.as_slice() {
                            [Mixed::Array(told), Mixed::Array(parameters), Mixed::Int(position)] => {
                                let found = arguments::sharp_arguments_at(lent(told), lent(parameters), *position);
                                // SAFETY: the call gives one holder of its result.
                                unsafe { found.take() }
                            }
                            _ => return Err(Fault::Form),
                        },
                        (By::Exit, _) => {
                            sharp_runtime::handlers::exit(given.first().unwrap_or(&Mixed::Null));
                            return Err(Fault::Ended);
                        }
                        (By::Unsilence, _) => match given.as_slice() {
                            [Mixed::Int(was)] => {
                                ini::unsilence(*was);
                                Mixed::Null
                            }
                            _ => return Err(Fault::Form),
                        },
                        (By::Sited, _) => match <[Mixed; 3]>::try_from(given) {
                            Ok([made, file, line]) => names::sited(made, file, line),
                            Err(_) => return Err(Fault::Form),
                        },
                        (By::Static, [class, held, ..]) => names::invoke_static(class, held, given, from),
                        (By::Function, [held, file, line, ..]) => {
                            let line =
                                str::from_utf8(line).ok().and_then(|line| line.parse().ok()).ok_or(Fault::Form)?;
                            names::calling_at(file, line, from, from, || names::invoke_function(held, given))
                        }
                        (By::Object, [held, ..]) => names::invoke_method(held, given, from),
                        _ => return Err(Fault::Form),
                    };
                    value!(to) = called!(returned);
                }
                Instruction::Publish { kept, leaving } => {
                    if !code.globals.is_empty() {
                        publish(&code.globals, function, v, kept, leaving);
                    }
                }
                Instruction::Load => {
                    if !code.globals.is_empty() {
                        load(&code.globals, function, v);
                    }
                }
                Instruction::Unset { to } => value!(to) = unset(),
                Instruction::Throw { from } => throw!(value!(from).clone()),
                Instruction::Pending => {
                    if let Some(raised) = sharp_runtime::cycles::sharp_pending_take() {
                        throw!(Mixed::Object(raised));
                    }
                }
                Instruction::Try { exception, to } => {
                    tries.push(Handler { depth: frames.len(), at: to as usize, exception });
                }
                Instruction::EndTry => {
                    tries.pop();
                }
                Instruction::CatchIf { exception, name, to } => {
                    let class = written.caught.get(name as usize).ok_or(Fault::Form)?;
                    if names::is_a(&value!(exception), class) {
                        go!(to as usize);
                    }
                }
                Instruction::Property { to, held, name, file, line } => {
                    let held = &value!(held);
                    let held = if is_unset(held) { &Mixed::Null } else { held };
                    let (name, file) = (&written.texts[name as usize], &written.texts[file as usize]);
                    let found = std_class::property(held, name, &AtomicUsize::new(0), file, || i64::from(line));
                    value!(to) = called!(found);
                }
                Instruction::Variable { to, from, name, file, line } => {
                    if is_unset(&value!(from)) {
                        let (name, file) = (&written.texts[name as usize], &written.texts[file as usize]);
                        value!(to) = Mixed::Null;
                        called!(names::warn_undefined(name, file, i64::from(line)));
                    } else {
                        value!(to) = value!(from).clone();
                    }
                }
                Instruction::Defined { to, from } => {
                    value!(to) = if is_unset(&value!(from)) { Mixed::Null } else { value!(from).clone() };
                }
                Instruction::ShareEntry { to, array, key } => {
                    // A byte of a string is no variable, which a reference could name.
                    if matches!(value!(array), Mixed::String(_))
                        && let Some(error) = names::made(b"Error", "Cannot create references to/from string offsets")
                    {
                        throw!(error);
                    }
                    // A loop by reference over an object that is no iterator names each property it walks.
                    let property = walks_properties(&value!(array)).then(|| match &value!(key) {
                        Mixed::String(name) => shared::of_property(&value!(array), name),
                        Mixed::Int(name) => shared::of_property(&value!(array), name.to_string().as_bytes()),
                        _ => None,
                    });
                    let shared = match property.flatten() {
                        Some(shared) => shared,
                        None => {
                            let key = compiled::key(&value!(key));
                            array_mut(&mut value!(array))?.share(&key)
                        }
                    };
                    value!(to) = shared.into_value();
                }
                Instruction::BindEntry { array, key, shared } => {
                    let key = key.map(|key| compiled::key(&value!(key)));
                    let held = Shared::of_value(&value!(shared)).ok_or(Fault::Form)?;
                    let array = array_mut(&mut value!(array))?;
                    match key {
                        Some(key) => array.bind(key, held),
                        None => array.bind_next(held),
                    }
                }
                Instruction::SharedNew { to, from } => {
                    value!(to) = Shared::new(value!(from).clone()).into_value();
                }
                Instruction::SharedOf { to, from } => {
                    let held = value!(from).clone();
                    value!(to) = Shared::of_value(&held).unwrap_or_else(|| Shared::new(held)).into_value();
                }
                Instruction::Superglobal { to, name } => {
                    let name = written.texts.get(name as usize).ok_or(Fault::Form)?;
                    value!(to) = statics::sharp_superglobal(ManuallyDrop::new(name.clone())).into_value();
                }
                Instruction::SharedRead { to, from } => {
                    let shared = Shared::of_value(&value!(from));
                    value!(to) = shared.ok_or(Fault::Form)?.get();
                }
                Instruction::SharedWrite { shared, from } => {
                    let held = Shared::of_value(&value!(shared));
                    held.ok_or(Fault::Form)?.set(value!(from).clone());
                }
                Instruction::IsNull { to, from } => word!(to) = i64::from(matches!(value!(from), Mixed::Null)),
                Instruction::Return { value } => {
                    let value = word!(value);
                    let Some(frame) = frames.pop() else {
                        return Ok(match returns {
                            Some(Type::Bool) => Mixed::Bool(value != 0),
                            Some(Type::Float) => Mixed::Float(float(value)),
                            Some(_) => Mixed::Int(value),
                            None => Mixed::Null,
                        });
                    };
                    v[..code.values].fill(Mixed::Null);
                    (function, at, base, value_base) = (frame.function, frame.at, frame.words, frame.values);
                    code = written.functions.get(function).ok_or(Fault::Form)?;
                    words[base + frame.to.at as usize] = value;
                    break;
                }
                Instruction::ReturnValue { value } => {
                    // The first function's registers are its caller's scope, so its result is a holder of its own.
                    let value = if frames.is_empty() {
                        value!(value).clone()
                    } else {
                        std::mem::replace(&mut value!(value), Mixed::Null)
                    };
                    let Some(frame) = frames.pop() else {
                        return Ok(value);
                    };
                    v[..code.values].fill(Mixed::Null);
                    (function, at, base, value_base) = (frame.function, frame.at, frame.words, frame.values);
                    code = written.functions.get(function).ok_or(Fault::Form)?;
                    values[value_base + frame.to.at as usize] = value;
                    break;
                }
                Instruction::Line { text } => line.extend_from_slice(&written.texts[text as usize]),
                Instruction::LineInt { from } => {
                    line.extend_from_slice(word!(from).to_string().as_bytes());
                }
                Instruction::LineValue { from } => line.extend_from_slice(&compiled::text(&value!(from))),
                Instruction::EndLine { breaks } => {
                    if breaks {
                        line.push(b'\n');
                    }
                    output.write_all(&line).map_err(|_| Fault::Output)?;
                    line.clear();
                }
                Instruction::Join { to, first, count } => {
                    let mut joined = Vec::new();
                    for at in (first as usize..).take(count as usize) {
                        // An object joins as what its `__toString` gives.
                        if matches!(&v[at], held @ Mixed::Object(_) if names::has_method(&names::class_of(held, b""), TO_TEXT))
                        {
                            let object = v[at].clone();
                            v[at] = called!(names::invoke_method(TO_TEXT, vec![object], b""));
                        }
                        joined.extend_from_slice(text(&v[at])?);
                    }
                    value!(to) = Mixed::String(Text::new(joined));
                }
                Instruction::IntToText { to, from } => {
                    value!(to) = Mixed::String(sharp_runtime::value::sharp_text_int(word!(from)));
                }
                Instruction::TextLength { to, from } => word!(to) = text(&value!(from))?.len() as i64,
                Instruction::SameObject { to, left, right } => {
                    word!(to) = i64::from(value!(left).identical(&value!(right)));
                }
                Instruction::TextEqual { to, left, right } => {
                    word!(to) = i64::from(text(&value!(left))? == text(&value!(right))?);
                }
                Instruction::Box { to, from } => value!(to) = Mixed::Int(word!(from)),
                Instruction::BoxBool { to, from } => value!(to) = Mixed::Bool(word!(from) != 0),
                Instruction::BoxFloat { to, from } => value!(to) = Mixed::Float(float(word!(from))),
                Instruction::CastInt { to, from } => word!(to) = compiled::int(&value!(from)),
                Instruction::CastText { to, from } => {
                    value!(to) = match &value!(from) {
                        held @ Mixed::Object(_) if names::has_method(&names::class_of(held, b""), TO_TEXT) => {
                            let object = value!(from).clone();
                            called!(names::invoke_method(TO_TEXT, vec![object], b""))
                        }
                        held => called!(Mixed::String(compiled::text(held))),
                    };
                }
                Instruction::CastFloat { to, from } => word!(to) = bits(compiled::float_of(&value!(from))),
                Instruction::CastBool { to, from } => word!(to) = i64::from(value!(from).to_bool()),
                Instruction::AddInts { .. }
                | Instruction::AddIntsImmediate { .. }
                | Instruction::AddIntsWord { .. }
                | Instruction::AddWordInts { .. }
                | Instruction::AddIntsFrom { .. }
                | Instruction::SubtractInts { .. }
                | Instruction::SubtractIntsImmediate { .. }
                | Instruction::SubtractIntsWord { .. }
                | Instruction::SubtractWordInts { .. }
                | Instruction::SubtractIntsFrom { .. }
                | Instruction::MultiplyInts { .. }
                | Instruction::MultiplyIntsImmediate { .. }
                | Instruction::MultiplyIntsWord { .. }
                | Instruction::MultiplyWordInts { .. }
                | Instruction::MultiplyIntsFrom { .. }
                | Instruction::RemainderInts { .. }
                | Instruction::RemainderIntsImmediate { .. }
                | Instruction::RemainderIntsWord { .. }
                | Instruction::RemainderWordInts { .. }
                | Instruction::RemainderIntsFrom { .. }
                | Instruction::Ints { .. }
                | Instruction::IntsImmediate { .. }
                | Instruction::IntsWord { .. }
                | Instruction::WordInts { .. }
                | Instruction::IntsFrom { .. }
                | Instruction::JumpEqual { .. }
                | Instruction::JumpEqualImmediate { .. }
                | Instruction::JumpEqualWord { .. }
                | Instruction::JumpNotEqual { .. }
                | Instruction::JumpNotEqualImmediate { .. }
                | Instruction::JumpNotEqualWord { .. }
                | Instruction::JumpLess { .. }
                | Instruction::JumpLessImmediate { .. }
                | Instruction::JumpLessWord { .. }
                | Instruction::JumpLessOrEqual { .. }
                | Instruction::JumpLessOrEqualImmediate { .. }
                | Instruction::JumpLessOrEqualWord { .. }
                | Instruction::JumpGreater { .. }
                | Instruction::JumpGreaterImmediate { .. }
                | Instruction::JumpGreaterWord { .. }
                | Instruction::JumpGreaterOrEqual { .. }
                | Instruction::JumpGreaterOrEqualImmediate { .. }
                | Instruction::JumpGreaterOrEqualWord { .. } => {
                    next = next.wrapping_sub(1);
                    on_words!();
                }
                Instruction::Operator { operator, to, left, right } => {
                    // Two `int`s whose answer is in range need none of what follows.
                    if let (&Mixed::Int(one), &Mixed::Int(two)) = (&value!(left), &value!(right))
                        && let Some(result) = of_ints(operator, one, two)
                    {
                        value!(to) = result;
                    } else {
                        // PHP refuses an array or an object before it looks for a zero. The operator on a `string`
                        // first warns of it or refuses it, so it finds the zero itself.
                        let typed = [&value!(left), &value!(right)]
                            .into_iter()
                            .all(|value| !compiled::refuses(value) && !matches!(value, Mixed::String(_)));
                        if typed && let Some(modulo) = compiled::divides_by_zero(u64::from(operator), &value!(right)) {
                            let fault = if modulo { Fault::ModuloByZero } else { Fault::DivideByZero };
                            divided!(Err::<(), Fault>(fault));
                        }
                        value!(to) = called!(compiled::operator(u64::from(operator), &value!(left), &value!(right)));
                    }
                }
                Instruction::Check { mask, to, from, told, classes } => {
                    let classes = written.texts.get(classes as usize).ok_or(Fault::Form)?;
                    let held = value!(from).clone();
                    let read = if names::is_of_another(&held, classes) {
                        Err(held)
                    } else {
                        compiled::read_as(held, u64::from(mask))
                    };
                    match read {
                        Ok(read) => value!(to) = read,
                        Err(held) => {
                            let told = written.texts.get(told as usize).ok_or(Fault::Form)?;
                            let why = compiled::refusal(&held, told);
                            let Some(error) = names::made(b"TypeError", &why) else {
                                return Err(Fault::Form);
                            };
                            throw!(error);
                        }
                    }
                }
                Instruction::InstanceOf { to, from, class } => {
                    match names::instance_of(&value!(from), &value!(class)) {
                        Some(is) => word!(to) = i64::from(is),
                        None => {
                            let Some(error) = names::made(b"Error", names::NO_CLASS_NAME) else {
                                return Err(Fault::Form);
                            };
                            throw!(error);
                        }
                    }
                }
                Instruction::Instance { to, from, name, told } => {
                    let class = written.texts.get(name as usize).ok_or(Fault::Form)?;
                    let told = written.texts.get(told as usize).ok_or(Fault::Form)?;
                    let held = value!(from).clone();
                    if names::is_a(&held, class) {
                        value!(to) = held;
                    } else {
                        let why = compiled::refusal(&held, told);
                        let Some(error) = names::made(b"TypeError", &why) else {
                            return Err(Fault::Form);
                        };
                        throw!(error);
                    }
                }
                Instruction::Null { to } => value!(to) = Mixed::Null,
                Instruction::Variables { to, scope } => {
                    let held = written.scopes.get(scope as usize).ok_or(Fault::Form)?;
                    value!(to) = Mixed::Array(variables_of(held, v));
                }
                Instruction::Compact { to, held, named, file, line } => {
                    let (Mixed::Array(held), Mixed::Array(named)) = (&value!(held), &value!(named)) else {
                        return Err(Fault::Form);
                    };
                    let file = written.texts.get(file as usize).ok_or(Fault::Form)?;
                    let found = listed::sharp_compact(held.clone(), named.clone(), file.clone(), i64::from(line));
                    value!(to) = Mixed::Array(found);
                }
                Instruction::Run { to, runs, code: run, once, file, scope } => {
                    let held = written.scopes.get(scope as usize).ok_or(Fault::Form)?;
                    let mut variables = variables_of(held, v);
                    // The text takes the script's globals from their table, once its variables are read.
                    if !code.globals.is_empty() {
                        publish(&code.globals, function, v, NONE, false);
                    }
                    let run = compiled::text(&value!(run));
                    let file = String::from_utf8_lossy(&written.texts[file as usize]);
                    let from = if frames.is_empty() && code.class.is_empty() { class } else { code.class.as_slice() };
                    let global = function == 0 && frames.is_empty() && !statics::runs_in_function();
                    let before = statics::in_function(!global);
                    let ran = eval::run_from_text(runs, &run, once, &file, &mut variables, this.clone(), from);
                    let _ = statics::in_function(before);
                    let mut rest = None;
                    for (name, register) in held {
                        if &**name == REST {
                            rest = Some(*register);
                            continue;
                        }
                        let key = Key::Text(name.clone());
                        value!(*register) = variables.get(&key).unwrap_or_else(unset);
                        variables.remove(&key);
                    }
                    if let Some(register) = rest {
                        value!(register) = Mixed::Array(variables);
                    }
                    if !code.globals.is_empty() {
                        load(&code.globals, function, v);
                    }
                    value!(to) = called!(ran);
                }
                Instruction::Echo { from } => {
                    let Mixed::String(text) = &value!(from) else {
                        return Err(Fault::Form);
                    };
                    output.write_all(text).map_err(|_| Fault::Output)?;
                }
                Instruction::NewArray { to } => value!(to) = Mixed::Array(Array::new()),
                Instruction::Literal { to, literal } => value!(to) = written.literals[literal as usize].clone(),
                Instruction::Push { array, value } => {
                    let value = value!(value).clone();
                    match object_entries(&value!(array)) {
                        Some(held) => {
                            let passed = vec![held, Mixed::Null, value];
                            called!(names::invoke_method(b"offsetSet", passed, b""));
                        }
                        None if writes_as_array(&value!(array)) => array_mut(&mut value!(array))?.push(value),
                        None => {
                            called!({
                                offsets::push(&mut value!(array), &value);
                                Mixed::Null
                            });
                        }
                    }
                }
                Instruction::Spread { array, values, done } => {
                    let values = value!(values).clone();
                    if matches!(values, Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_)) {
                        compiled::spread(array_mut(&mut value!(array))?, &values);
                        go!(done as usize);
                    } else if !matches!(values, Mixed::Object(_)) || is_plain(&values) {
                        called!({
                            let message = "Only arrays and Traversables can be unpacked";
                            if !names::raise(b"Error", message) {
                                return Err(Fault::Form);
                            }
                            Mixed::Null
                        });
                        go!(done as usize);
                    }
                }
                Instruction::SpreadEntry { array, key, value } => {
                    let value = value!(value).clone();
                    match &value!(key) {
                        Mixed::Int(_) => array_mut(&mut value!(array))?.push(value),
                        Mixed::String(_) => {
                            let key = compiled::key(&value!(key));
                            array_mut(&mut value!(array))?.insert(key, value);
                        }
                        _ => {
                            called!({
                                let message = "Keys must be of type int|string during array unpacking";
                                if !names::raise(b"Error", message) {
                                    return Err(Fault::Form);
                                }
                                Mixed::Null
                            });
                        }
                    }
                }
                Instruction::Insert { array, key, value } => {
                    let value = value!(value).clone();
                    match object_entries(&value!(array)) {
                        Some(held) => {
                            let passed = vec![held, value!(key).clone(), value];
                            called!(names::invoke_method(b"offsetSet", passed, b""));
                        }
                        None if writes_as_array(&value!(array)) => {
                            let key = compiled::key(&value!(key));
                            array_mut(&mut value!(array))?.insert(key, value);
                        }
                        None => {
                            let key = value!(key).clone();
                            called!({
                                offsets::set(&mut value!(array), &key, &value);
                                Mixed::Null
                            });
                        }
                    }
                }
                Instruction::Increment { array, key } => {
                    let Ok([held, key]) = v.get_disjoint_mut([usize::from(array), usize::from(key)]) else {
                        return Err(Fault::Form);
                    };
                    let written = array_mut(held)?;
                    called!(compiled::with_key(key, |key| compiled::increment(written, key)));
                }
                Instruction::Get { to, array, key } => {
                    value!(to) = match object_entries(&value!(array)) {
                        Some(held) => {
                            let passed = vec![held, value!(key).clone()];
                            called!(names::invoke_method(b"offsetGet", passed, b""))
                        }
                        // A script reads an entry of any value.
                        None => match &value!(array) {
                            Mixed::String(text) => {
                                let (text, at) = (text.clone(), value!(key).clone());
                                let (file, line) = line_of(written, code, here!())
                                    .map_or((&[][..], 0), |(file, line)| (&**file, i64::from(line)));
                                called!(names::calling_at(file, line, b"", b"", || offsets::byte_at(&text, &at)))
                            }
                            Mixed::Null | Mixed::Bool(_) | Mixed::Int(_) | Mixed::Float(_) => Mixed::Null,
                            held => {
                                let held = array_of(held)?;
                                compiled::with_key(&value!(key), |key| held.get(key)).unwrap_or(Mixed::Null)
                            }
                        },
                    };
                }
                Instruction::Isset { to, array, key } => {
                    word!(to) = i64::from(is_set!(array, key));
                }
                Instruction::JumpIfIsset { array, key, to } => {
                    jump_unless!(!is_set!(array, key), to);
                }
                Instruction::JumpUnlessIsset { array, key, to } => {
                    jump_unless!(is_set!(array, key), to);
                }
                Instruction::IncrementSet { array, key, to } => {
                    let Ok([held, key]) = v.get_disjoint_mut([usize::from(array), usize::from(key)]) else {
                        return Err(Fault::Form);
                    };
                    let written = array_mut(held)?;
                    if called!(compiled::with_key(key, |key| compiled::increment_set(written, key))) {
                        go!(to as usize);
                    }
                }
                Instruction::Count { to, array } => word!(to) = array_of(&value!(array))?.len() as i64,
                Instruction::Yield { to, key, value, dropped } => {
                    let key = (key != NONE).then(|| value!(key).clone());
                    pause!(key, value!(value).clone(), to, here!(), false, dropped);
                }
                Instruction::YieldFrom { to, from, sent, position, dropped } => {
                    let resume = here!() - 1;
                    let first = word!(position) == 0;
                    match &value!(from) {
                        Mixed::Object(object) if generator::is_one(object) => {
                            let inner = object.clone();
                            word!(position) = 1;
                            if !first {
                                let thrown = suspension.as_deref_mut().and_then(|held| held.thrown.take());
                                let sent = value!(sent).clone();
                                ran!(generator::delegate(&inner, sent, thrown));
                            }
                            if let Some((key, held)) = ran!(generator::current(&inner)) {
                                pause!(Some(key), held, sent, resume, true, dropped);
                            }
                            value!(to) = ran!(generator::returned(&inner));
                        }
                        // An `IteratorAggregate` hands over to the iterator it gives, which the register then holds.
                        Mixed::Object(_) if first && is_aggregate(&value!(from)) => {
                            let subject = value!(from).clone();
                            let own = code.class.as_slice();
                            value!(from) = called!(names::invoke_method(b"getIterator", vec![subject], own));
                            next = next.wrapping_sub(1);
                        }
                        Mixed::Object(object) => {
                            let inner = Mixed::Object(object.clone());
                            let own = code.class.as_slice();
                            let call = |name: &[u8]| names::invoke_method(name, vec![inner.clone()], own);
                            let step: &[u8] = if first { b"rewind" } else { b"next" };
                            word!(position) = 1;
                            called!(call(step));
                            if called!(call(b"valid")).to_bool() {
                                let key = called!(call(b"key"));
                                pause!(Some(key), called!(call(b"current")), sent, resume, true, dropped);
                            }
                            value!(to) = Mixed::Null;
                        }
                        _ => match array_of(&value!(from))?.entry_from(word!(position) as usize) {
                            Some((next, key, held)) => {
                                word!(position) = next as i64;
                                pause!(Some(compiled::key_value(&key)), held, sent, resume, true, dropped);
                            }
                            None => value!(to) = Mixed::Null,
                        },
                    }
                }
                Instruction::Next { array, position, key, value, to, .. }
                    if matches!(value!(array), Mixed::Object(_)) && std_class::is_one(&value!(array)) =>
                {
                    let subject = value!(array).clone();
                    match std_class::walk(&subject, word!(position) as usize, key != NONE, b"", (b"", 0)) {
                        Some((next, found, held)) => {
                            if let Some(found) = found {
                                value!(key) = found;
                            }
                            value!(value) = held;
                            word!(position) = next as i64;
                        }
                        None => go!(to as usize),
                    }
                }
                Instruction::Next { array, position, key, value, to: done, .. }
                    if matches!(value!(array), Mixed::Object(_)) && generator::is_in(&value!(array)) =>
                {
                    let walked = object_of(&value!(array))?.clone();
                    let first = word!(position) == 0;
                    word!(position) = 1;
                    match ran!(generator::step(&walked, first)) {
                        Some((found, held)) => {
                            value!(value) = held;
                            if key != NONE {
                                value!(key) = found;
                            }
                        }
                        None => go!(done as usize),
                    }
                }
                // An `IteratorAggregate` is walked by the iterator it gives, which the loop holds in its place.
                Instruction::Next { array, position, .. }
                    if matches!(value!(array), Mixed::Object(_))
                        && word!(position) == 0
                        && is_aggregate(&value!(array)) =>
                {
                    let subject = value!(array).clone();
                    let own = code.class.as_slice();
                    value!(array) = called!(names::invoke_method(b"getIterator", vec![subject], own));
                    next = next.wrapping_sub(1);
                }
                // An object that is no iterator is walked by the properties the code here reaches.
                Instruction::Next { array, position, key, value, to: done, .. }
                    if matches!(value!(array), Mixed::Object(_)) && is_plain(&value!(array)) =>
                {
                    let subject = value!(array).clone();
                    let from = word!(position) as usize;
                    match std_class::walk(&subject, from, key != NONE, &code.class, (b"", 0)) {
                        Some((next, found, held)) => {
                            if let Some(found) = found {
                                value!(key) = found;
                            }
                            value!(value) = held;
                            word!(position) = next as i64;
                        }
                        None => go!(done as usize),
                    }
                }
                Instruction::Next { array, position, key, value, to: done, .. }
                    if matches!(value!(array), Mixed::Object(_)) =>
                {
                    let subject = value!(array).clone();
                    let own = code.class.as_slice();
                    let call = |name: &[u8]| names::invoke_method(name, vec![subject.clone()], own);
                    let step: &[u8] = if word!(position) == 0 { b"rewind" } else { b"next" };
                    word!(position) = 1;
                    called!(call(step));
                    if called!(call(b"valid")).to_bool() {
                        value!(value) = called!(call(b"current"));
                        if key != NONE {
                            value!(key) = called!(call(b"key"));
                        }
                    } else {
                        go!(done as usize);
                    }
                }
                Instruction::Next { array, position, key, value, site, to } => {
                    let from = word!(position) as usize;
                    let found = if site != u32::MAX {
                        let [file, line, ..] = &written.texts[site as usize..] else {
                            return Err(Fault::Form);
                        };
                        let line = str::from_utf8(line).ok().and_then(|line| line.parse().ok()).ok_or(Fault::Form)?;
                        let subject = value!(array).clone();
                        std_class::walk(&subject, from, key != NONE, b"", (file, line)).map(|(next, found, held)| {
                            if let Some(found) = found {
                                value!(key) = found;
                            }
                            (next, held)
                        })
                    } else if key == NONE {
                        array_of(&value!(array))?.value_from(from)
                    } else {
                        array_of(&value!(array))?.entry_from(from).map(|(next, found, held)| {
                            value!(key) = compiled::key_value(&found);
                            (next, held)
                        })
                    };
                    match found {
                        Some((next, held)) => {
                            value!(value) = held;
                            word!(position) = next as i64;
                        }
                        None => go!(to as usize),
                    }
                }
            }
        }
    }
}

#[inline]
fn object_of(value: &Mixed) -> Result<&Reference, Fault> {
    match value {
        Mixed::Object(object) => Ok(object),
        _ => Err(Fault::Form),
    }
}

/// Whether an entry written into the value goes into an array, which a null or unset one becomes.
#[inline]
fn writes_as_array(value: &Mixed) -> bool {
    matches!(value, Mixed::Array(_) | Mixed::Null) || is_unset(value)
}

/// The value, where it is an object, whose own methods answer `[...]`.
#[inline]
fn object_entries(value: &Mixed) -> Option<Mixed> {
    (matches!(value, Mixed::Object(_)) && !is_unset(value)).then(|| value.clone())
}

/// Whether the value is an object that is no iterator and gives none.
fn is_plain(value: &Mixed) -> bool {
    matches!(value, Mixed::Object(_)) && !is_unset(value) && {
        let class = names::class_of(value, b"");
        !names::has_method(&class, b"rewind") && !names::has_method(&class, b"getIterator")
    }
}

/// Whether `&$value[$key]` of the value is its property of the name: an object that is no iterator and answers no `[...]`.
fn walks_properties(value: &Mixed) -> bool {
    is_plain(value) && !names::has_method(&names::class_of(value, b""), b"offsetGet")
}

/// Whether the value is an object that is no iterator and gives one.
fn is_aggregate(value: &Mixed) -> bool {
    matches!(value, Mixed::Object(_)) && !is_unset(value) && {
        let class = names::class_of(value, b"");
        !names::has_method(&class, b"rewind") && names::has_method(&class, b"getIterator")
    }
}

/// The array lent to a call of the runtime, which drops no holder of it.
fn lent(array: &Array) -> ManuallyDrop<Array> {
    // SAFETY: the copy is never dropped, so the holder stays the array's, which outlives the call.
    ManuallyDrop::new(unsafe { std::ptr::read(array) })
}

#[inline]
fn array_of(value: &Mixed) -> Result<&Array, Fault> {
    match value {
        Mixed::Array(array) => Ok(array),
        _ => Err(Fault::Form),
    }
}

#[inline]
fn array_mut(value: &mut Mixed) -> Result<&mut Array, Fault> {
    // PHP makes an array of a null or unset variable that is written into.
    if matches!(value, Mixed::Null) || is_unset(value) {
        *value = Mixed::Array(Array::new());
    }
    match value {
        Mixed::Array(array) => Ok(array),
        _ => Err(Fault::Form),
    }
}

/// The class of the object a variable of a text holds while it is unset, which no class of a program has.
const UNSET: u32 = u32::MAX;

fn unset() -> Mixed {
    Mixed::Object(Reference::instance(UNSET, UNSET, 0))
}

fn is_unset(value: &Mixed) -> bool {
    matches!(value, Mixed::Object(object) if object.class() == Some(UNSET))
}

#[inline]
fn text(value: &Mixed) -> Result<&[u8], Fault> {
    match value {
        Mixed::String(text) => Ok(text),
        _ => Err(Fault::Form),
    }
}

/// PHP's `isset($array[$key])`.
#[inline]
fn isset(array: &Mixed, key: &Mixed) -> Result<bool, Fault> {
    if let Mixed::String(text) = array {
        return Ok(offsets::has_byte(text, key));
    }
    let held = array_of(array)?;

    Ok(compiled::with_key(key, |key| held.is_set(key)))
}

#[inline]
fn float(word: i64) -> f64 {
    f64::from_bits(word.cast_unsigned())
}

#[inline]
fn bits(value: f64) -> i64 {
    value.to_bits().cast_signed()
}

fn unary(operator: Unary, value: i64) -> Result<i64, Fault> {
    Ok(match operator {
        Unary::NegateInt => value.checked_neg().ok_or(Fault::Overflow)?,
        Unary::NegateFloat => bits(-float(value)),
        Unary::Not => value ^ 1,
        Unary::BitwiseNot => !value,
        Unary::SquareRoot => bits(float(value).sqrt()),
    })
}

/// The `int` operators that have no instruction of their own.
fn integers(operator: Binary, left: i64, right: i64) -> Result<i64, Fault> {
    Ok(match operator {
        Binary::Divide if right == 0 => return Err(Fault::DivideByZero),
        Binary::Divide => left.checked_div(right).ok_or(Fault::Overflow)?,
        Binary::Compare => left.cmp(&right) as i64,
        Binary::BitwiseAnd => left & right,
        Binary::BitwiseOr => left | right,
        Binary::BitwiseXor => left ^ right,
        Binary::Equal => i64::from(left == right),
        Binary::NotEqual => i64::from(left != right),
        Binary::Less => i64::from(left < right),
        Binary::LessOrEqual => i64::from(left <= right),
        Binary::Greater => i64::from(left > right),
        Binary::GreaterOrEqual => i64::from(left >= right),
        _ => return Err(Fault::Form),
    })
}

#[inline]
fn floats(operator: Binary, left: f64, right: f64) -> Result<i64, Fault> {
    Ok(match operator {
        Binary::Add => bits(left + right),
        Binary::Subtract => bits(left - right),
        Binary::Multiply => bits(left * right),
        Binary::Equal => i64::from(left == right),
        Binary::NotEqual => i64::from(left != right),
        Binary::Less => i64::from(left < right),
        Binary::LessOrEqual => i64::from(left <= right),
        Binary::Greater => i64::from(left > right),
        Binary::GreaterOrEqual => i64::from(left >= right),
        _ => return Err(Fault::Form),
    })
}
