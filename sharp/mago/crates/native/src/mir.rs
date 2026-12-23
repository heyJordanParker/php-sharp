//! The middle form: a program as functions of statements, with every name resolved and every call naming the one
//! function it runs. LLVM reads it, and so does the interpreter of PHP made while running.

/// A program, which starts at its [`Program::main`] function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub functions: Vec<Function>,
    pub main: FunctionId,
}

/// A function's place in [`Program::functions`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FunctionId(pub usize);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    /// The name a stack trace prints, such as `App\Commands::main`.
    pub name: Vec<u8>,
    pub body: Vec<Statement>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Statement {
    Call(Call),
    /// Ends the function with an exit code.
    Return(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    Function(FunctionId),
    /// `Console.writeLine`, whose body is sharp/runtime's.
    WriteLine(Vec<u8>),
}
