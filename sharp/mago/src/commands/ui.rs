//! `sharp ui add`, which copies a component of shadcn's registry, written in PHP#, into the project's `app/Components/`.
//! The app owns each file it writes, so it writes over none.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use clap::Subcommand;

use self::registry::COMPONENTS;
use self::registry::STYLES;

mod registry;

/// The folder a component's files go into.
const FOLDER: &str = "app/Components";

/// Adds components to the project: `sharp ui add <component>`.
#[derive(Parser, Debug)]
#[command(name = "ui", about = "Add a component of shadcn's registry to the project")]
pub struct UiCommand {
    #[command(subcommand)]
    pub command: UiSubcommand,
}

#[derive(Subcommand, Debug)]
pub enum UiSubcommand {
    /// Copy a component, and each component it draws, into `app/Components/`.
    ///
    /// **Usage**: `sharp ui add <component>`
    #[command(name = "add")]
    Add(UiAddCommand),
}

#[derive(Parser, Debug)]
pub struct UiAddCommand {
    /// The components, by shadcn's names, as `button` or `alert-dialog`.
    #[arg(required = true)]
    pub components: Vec<String>,
}

impl UiCommand {
    pub fn execute(&self, workspace: &Path) -> ExitCode {
        let UiSubcommand::Add(add) = &self.command;

        match write(workspace, &add.components) {
            Ok(written) => {
                for file in written {
                    println!("Wrote {file}.");
                }

                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("error: {message}");

                ExitCode::FAILURE
            }
        }
    }
}

/// Writes each file of `components`, and of each component they draw, that the project in `workspace` doesn't have, and
/// gives their paths. It writes nothing when a name is no component's, or the project has a file of a component named.
fn write(workspace: &Path, components: &[String]) -> Result<Vec<String>, String> {
    let settings = mago_database::workspace::settings(workspace)
        .map_err(|error| format!("{}: {error}", mago_database::project::FILE))?
        .ok_or_else(|| format!("{} is no PHP# project: it has no sharp.toml.", workspace.display()))?;
    let namespace = settings
        .table
        .get("workspace")
        .and_then(|workspace| workspace.get("namespace"))
        .and_then(toml::Value::as_str)
        .ok_or_else(|| "sharp.toml names no `namespace` under `[workspace]`.".to_owned())?;

    let mut files = BTreeMap::new();
    for component in components {
        let parts = parts(component).ok_or_else(|| {
            let names: Vec<&str> = COMPONENTS.iter().map(|(name, _)| *name).collect();

            format!("there is no component `{component}`. These are: {}.", names.join(", "))
        })?;
        for (file, text) in parts {
            if workspace.join(FOLDER).join(file).exists() {
                return Err(format!("{FOLDER}/{file} is there already, and it is yours, so nothing is written."));
            }
            files.insert(*file, *text);
        }
    }

    let mut asked: Vec<&str> = files.values().copied().collect();
    while let Some(text) = asked.pop() {
        for (_, parts) in COMPONENTS {
            let draws = parts.iter().any(|(file, _)| names(text, file.split('.').next().unwrap_or(file)));
            for (file, text) in parts.iter().filter(|_| draws) {
                if !files.contains_key(file) && !workspace.join(FOLDER).join(file).exists() {
                    files.insert(file, text);
                    asked.push(text);
                }
            }
        }
    }

    let mut written = Vec::new();
    let mut put = |path: String, text: &str| {
        let target = workspace.join(&path);
        target
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&target, text))
            .map_err(|error| format!("{path} can't be written: {error}."))?;
        written.push(path);

        Ok::<(), String>(())
    };
    for (file, text) in files {
        put(format!("{FOLDER}/{file}"), &text.replace("{{namespace}}", namespace))?;
    }
    if !workspace.join("app/Web.css").exists() {
        put("app/Web.css".to_owned(), STYLES)?;
    }

    Ok(written)
}

/// The files of the component named `name`, by file name.
fn parts(name: &str) -> Option<&'static [(&'static str, &'static str)]> {
    COMPONENTS.iter().find(|(component, _)| *component == name).map(|(_, parts)| *parts)
}

/// Whether `text` writes `class` as a word of its own.
fn names(text: &str, class: &str) -> bool {
    text.match_indices(class).any(|(at, _)| {
        let part = |character: char| character.is_alphanumeric() || character == '_';

        !text[..at].ends_with(part) && !text[at + class.len()..].starts_with(part)
    })
}
