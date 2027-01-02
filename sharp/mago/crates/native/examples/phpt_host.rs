//! The program `sharp/bin/phpt` runs each test through. Named alone, the program it writes requires `zc.ini.php` of its
//! folder, which sets the test's ini settings, then `zc.php`, so the file runs as text. Named with a test's file, the
//! program it writes is that file compiled.

use std::env;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use mago_native::link::Library;
use mago_native::link::System;
use mago_native::mir::Expression;
use mago_native::mir::Function;
use mago_native::mir::FunctionId;
use mago_native::mir::Program;
use mago_native::mir::Statement;
use mago_native::mir::Type;
use mago_native::php::Compiled;
use sharp_runtime::library;

const SOURCE: &[u8] = b"<?php class Host { public static function run(int $n): int {
    require 'zc.ini.php';
    require 'zc.php';
    return 0;
} }";

fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut arguments = env::args().skip(1);
    let written = PathBuf::from(arguments.next().ok_or("name the program to write")?);
    let program = match arguments.next() {
        Some(file) => match compiled(&file)? {
            Some(program) => program,
            None => return Ok(ExitCode::from(255)),
        },
        None => host()?,
    };
    written_as(&program, &written)?;

    Ok(ExitCode::SUCCESS)
}

/// The program that runs the folder's files as text.
fn host() -> Result<Program, Box<dyn std::error::Error>> {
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

    Ok(Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })
}

/// The program that is the file compiled, or `None` once it printed the error the engine gives as it compiles it.
fn compiled(file: &str) -> Result<Option<Program>, Box<dyn std::error::Error>> {
    let source = std::fs::read(file)?;
    // Nothing is compiled before the file runs, so each class and declaration is the file's own.
    let asked = Compiled { class: |_| false, interface: |_| false, writes: library::writes, declares: |_| false };
    let script = match mago_native::php::lower_file(file, &source, asked) {
        Ok(script) => script,
        Err(refused) => {
            if let Some((message, line)) = mago_native::php::parse_error(file, &source) {
                writeln!(std::io::stdout(), "\nParse error: {message} in {file} on line {line}")?;
            } else if refused.construct.starts_with("Fatal error: ") {
                let before = source.get(..refused.offset as usize).unwrap_or(&source);
                let line = before.split(|&byte| byte == b'\n').count();
                writeln!(std::io::stdout(), "\n{} in {} on line {line}", refused.construct, refused.file)?;
            } else {
                return Err(refused.to_string().into());
            }

            return Ok(None);
        }
    };
    let mut functions = script.functions;
    let main = FunctionId(functions.len());
    functions.push(Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::Evaluate(Expression::Runtime("sharp_script_scope", Type::Bool, Vec::new())),
            // The first function runs the file's top-level statements.
            Statement::Evaluate(Expression::Call(FunctionId(0), Vec::new())),
            Statement::Return(Some(Expression::Int(0))),
        ],
    });

    Ok(Some(Program { classes: script.classes, functions, main, worker: None, facts: Vec::new(), acyclic: false }))
}

fn written_as(program: &Program, written: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let object = written.with_extension("o");
    let archive: PathBuf = env::var("SHARP_EVAL_ARCHIVE")?.into();
    let ending = mago_native::llvm::write_object(program, &archive, &object, 3)?;
    let libraries: PathBuf = env::var("SHARP_SYSTEM_LIBRARIES")?.into();
    let system = if cfg!(target_os = "macos") { System::MacOs { sdk: libraries } } else { System::Musl { libraries } };
    // A test's file runs as text, so the program can't know which functions it names, and links each library there is.
    let libraries: Vec<Library> = Library::ALL.into_iter().filter(|one| one.folder(&archive).is_dir()).collect();
    mago_native::link::link(&object, &archive, ending, &libraries, &system, written, true)?;

    Ok(())
}
