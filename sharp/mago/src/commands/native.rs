//! `sharp debug native`, which compiles `app/Commands.sharp` to a native executable. Only a build with the `native`
//! feature holds it.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_native::link::System;
use mago_server::Server;

use crate::commands::analyze::decode_prelude;
use crate::commands::analyze::server_settings;
use crate::config::Configuration;
use crate::error::Error;
use crate::utils::create_orchestrator;

/// The program a console project runs.
const PROGRAM: &str = "app/Commands.sharp";

#[derive(Parser, Debug)]
pub struct NativeCommand {
    /// The executable to write.
    pub executable: PathBuf,

    /// sharp/runtime's static library.
    #[arg(long, value_name = "ARCHIVE")]
    pub runtime: PathBuf,

    /// The macOS SDK, or the folder of musl's `libc.a` and start files.
    #[arg(long, value_name = "FOLDER")]
    pub system: PathBuf,
}

impl NativeCommand {
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let orchestrator = create_orchestrator(&configuration, color_choice, false, false);
        let database = orchestrator.load_database(&configuration.source.workspace, true, None, None)?;
        let mut server = Server::new(database.into_static(), decode_prelude, server_settings(&orchestrator));
        server.analyze_changed()?;
        let programs = server.checked_programs(
            |file| file.name.as_ref() == PROGRAM.as_bytes(),
            |checked, codebase| mago_native::front::lower(checked, codebase),
        )?;
        let program = match programs.into_iter().next() {
            Some(Ok(Ok(program))) => program,
            Some(Ok(Err(unsupported))) => return Ok(refuse(&unsupported.to_string())),
            Some(Err(issues)) => {
                let messages: Vec<String> = issues.iter().map(|issue| issue.message.clone()).collect();

                return Ok(refuse(&messages.join("\n")));
            }
            None => return Ok(refuse(&format!("The project has no {PROGRAM}."))),
        };

        let system = if cfg!(target_os = "macos") {
            System::MacOs { sdk: self.system }
        } else {
            System::Musl { libraries: self.system }
        };
        let object = self.executable.with_extension("o");
        let linked = mago_native::llvm::write_object(&program, &object)
            .and_then(|()| mago_native::link::link(&object, &self.runtime, &system, &self.executable));

        Ok(linked.map_or_else(|message| refuse(&message), |()| ExitCode::SUCCESS))
    }
}

fn refuse(message: &str) -> ExitCode {
    eprintln!("error: {message}");

    ExitCode::FAILURE
}
