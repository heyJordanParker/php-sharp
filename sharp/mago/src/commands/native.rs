//! `sharp debug native`, which compiles a project's classes under `app/` to a native executable. Only a build with the `native`
//! feature holds it.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_database::file::File;
use mago_native::front;
use mago_native::link::System;
use mago_reporting::IssueCollection;
use mago_server::Server;

use crate::commands::analyze::decode_prelude;
use crate::commands::analyze::server_settings;
use crate::config::Configuration;
use crate::error::Error;
use crate::utils::create_orchestrator;

/// How many sets of type arguments a program may use before its generics are taken to grow without end.
const SPECIALIZATIONS: usize = 10_000;

#[derive(Parser, Debug)]
pub struct NativeCommand {
    /// The executable to write.
    pub executable: PathBuf,

    /// sharp/runtime's static library, or for a web project sharp/runtime/web's.
    #[arg(long, value_name = "ARCHIVE")]
    pub runtime: PathBuf,

    /// The macOS SDK, or the folder of musl's `libc.a` and start files.
    #[arg(long, value_name = "FOLDER")]
    pub system: PathBuf,

    /// The class whose `value(line, value)` calls write the value, for `sharp/bin/spec`.
    #[arg(long, value_name = "CLASS")]
    pub records: Option<String>,
}

impl NativeCommand {
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let orchestrator = create_orchestrator(&configuration, color_choice, false, false);
        let database = orchestrator.load_database(&configuration.source.workspace, true, None, None)?;
        let mut server = Server::new(database.into_static(), decode_prelude, server_settings(&orchestrator));
        server.analyze_changed()?;
        let sources = |file: &File| file.name.starts_with(b"app/");
        let mut declared = Vec::new();
        for file in server.checked_programs(sources, front::declare)? {
            match file {
                Ok(Ok(classes)) => declared.extend(classes),
                Ok(Err(unsupported)) => return Ok(refuse(&unsupported.to_string())),
                Err(issues) => return Ok(refuse_all(&issues)),
            }
        }
        // A generic class or method is compiled for each set of type arguments the code uses, which lowering finds, so
        // it lowers the program again until it finds no more.
        let mut used = BTreeSet::new();
        let program = loop {
            let tables = match front::Tables::new(declared.clone(), &used, self.records.as_deref()) {
                Ok(tables) => tables,
                Err(message) => return Ok(refuse(&message)),
            };
            let mut functions = Vec::new();
            let mut found = used.clone();
            for file in
                server.checked_programs(sources, |checked, codebase| front::lower(checked, codebase, &tables))?
            {
                match file {
                    Ok(Ok(lowered)) => {
                        functions.extend(lowered.functions);
                        found.extend(lowered.used);
                    }
                    Ok(Err(unsupported)) => return Ok(refuse(&unsupported.to_string())),
                    Err(issues) => return Ok(refuse_all(&issues)),
                }
            }
            if found == used {
                break tables.program(functions);
            }
            if found.len() > SPECIALIZATIONS {
                return Ok(refuse("A generic class or method uses itself with a new type argument without end."));
            }
            used = found;
        };

        let system = if cfg!(target_os = "macos") {
            System::MacOs { sdk: self.system }
        } else {
            System::Musl { libraries: self.system }
        };
        let object = self.executable.with_extension("o");
        let written = if mago_native::web::serves(&program) {
            mago_native::llvm::write_web_object(&program, &serde_json::to_vec(&configuration.server)?, &object)
        } else {
            mago_native::llvm::write_object(&program, &object)
        };
        let linked = written
            .and_then(|()| mago_native::link::link(&object, &self.runtime, &system, &self.executable));

        Ok(linked.map_or_else(|message| refuse(&message), |()| ExitCode::SUCCESS))
    }
}

fn refuse_all(issues: &IssueCollection) -> ExitCode {
    let messages: Vec<&str> = issues.iter().map(|issue| issue.message.as_str()).collect();

    refuse(&messages.join("\n"))
}

fn refuse(message: &str) -> ExitCode {
    eprintln!("error: {message}");

    ExitCode::FAILURE
}
