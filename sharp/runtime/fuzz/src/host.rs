//! Writes the native program the `php` fuzzers run. Started by the name `php`, it runs a file as PHP's command line does.

use std::env;
use std::path::PathBuf;

use mago_native::link::System;
use mago_native::mir::Expression;
use mago_native::mir::Function;
use mago_native::mir::FunctionId;
use mago_native::mir::Program;
use mago_native::mir::Statement;
use mago_native::mir::Type;

/// A `require` in compiled PHP links the interpreter into the program, with PHP's own classes.
const SOURCE: &[u8] = b"<?php class Host { public static function run(int $n): int { require 'none.php'; return 0; } }";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let written = PathBuf::from(env::args().nth(1).ok_or("name the program to write")?);
    let archive = PathBuf::from(env::args().nth(2).ok_or("name the library it links")?);
    let sdk = PathBuf::from(env::args().nth(3).ok_or("name the system's libraries")?);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::Evaluate(Expression::Runtime("sharp_php_command_line", Type::Bool, Vec::new())),
            Statement::Evaluate(Expression::Call(FunctionId(1), vec![Expression::Int(0)])),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Host.php", SOURCE)], b"Host", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let object = written.with_extension("o");
    let ending = mago_native::llvm::write_object(&program, &archive, &object)?;
    let system = if cfg!(target_os = "macos") { System::MacOs { sdk } } else { System::Musl { libraries: sdk } };
    mago_native::link::link(&object, &archive, ending, &[], &system, &written)?;

    Ok(())
}
