//! The program `sharp/bin/phpt` runs each test through: compiled, it requires `zc.ini.php` of its folder, which sets the
//! test's ini settings, then `zc.php`, so the file runs as text.

use std::env;
use std::path::PathBuf;

use mago_native::link::Library;
use mago_native::link::System;
use mago_native::mir::Expression;
use mago_native::mir::Function;
use mago_native::mir::FunctionId;
use mago_native::mir::Program;
use mago_native::mir::Statement;
use mago_native::mir::Type;

const SOURCE: &[u8] = b"<?php class Host { public static function run(int $n): int {
    require 'zc.ini.php';
    require 'zc.php';
    return 0;
} }";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let written = PathBuf::from(env::args().nth(1).ok_or("name the program to write")?);
    let ran = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            // The test's file is the script, as when PHP runs it.
            Statement::Evaluate(Expression::Runtime("sharp_script_scope", Type::Bool, Vec::new())),
            // What a shutdown function prints comes after this, so the program prints nothing of its own.
            Statement::Evaluate(ran),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Host.php", SOURCE)], b"Host", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let object = written.with_extension("o");
    let archive: PathBuf = env::var("SHARP_EVAL_ARCHIVE")?.into();
    let ending = mago_native::llvm::write_object(&program, &archive, &object, 3)?;
    let libraries: PathBuf = env::var("SHARP_SYSTEM_LIBRARIES")?.into();
    let system = if cfg!(target_os = "macos") { System::MacOs { sdk: libraries } } else { System::Musl { libraries } };
    // A test's file runs as text, so the program can't know which functions it names, and links each library there is.
    let libraries: Vec<Library> = Library::ALL.into_iter().filter(|one| one.folder(&archive).is_dir()).collect();
    mago_native::link::link(&object, &archive, ending, &libraries, &system, &written, true)?;

    Ok(())
}
