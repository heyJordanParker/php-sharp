//! Builds a program of the middle form into an executable and runs it. `SHARP_RUNTIME_ARCHIVE` names sharp/runtime's
//! static library, and `SHARP_SYSTEM_LIBRARIES` the macOS SDK or musl's folder. Without the `llvm` feature it holds
//! nothing.

#![cfg(feature = "llvm")]
#![allow(clippy::panic_in_result_fn)]

use std::path::PathBuf;
use std::process::Command;

use mago_database::process;
use mago_native::link::System;
use mago_native::mir::Call;
use mago_native::mir::Function;
use mago_native::mir::FunctionId;
use mago_native::mir::Program;
use mago_native::mir::Statement;

#[test]
fn a_program_writes_its_line_and_exits_with_the_code_its_main_returns() -> Result<(), Box<dyn std::error::Error>> {
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        body: vec![Statement::Call(Call::WriteLine(b"Hello from cli.".to_vec())), Statement::Return(3)],
    };
    let program = Program { functions: vec![main], main: FunctionId(0) };
    let runtime = PathBuf::from(std::env::var("SHARP_RUNTIME_ARCHIVE")?);
    let libraries = PathBuf::from(std::env::var("SHARP_SYSTEM_LIBRARIES")?);
    let system = if cfg!(target_os = "macos") { System::MacOs { sdk: libraries } } else { System::Musl { libraries } };
    let folder = tempfile::tempdir()?;
    let object = folder.path().join("program.o");
    let executable = folder.path().join("program");

    mago_native::llvm::write_object(&program, &object)?;
    mago_native::link::link(&object, &runtime, &system, &executable)?;
    let output = process::output(&mut Command::new(&executable))?;

    assert_eq!(String::from_utf8(output.stdout)?, "Hello from cli.\n");
    assert_eq!(output.status.code(), Some(3));

    Ok(())
}
