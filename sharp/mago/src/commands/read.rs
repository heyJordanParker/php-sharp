//! `sharp read <target>...`: whole files, or their paths, of classes by their names or of paths.

use std::fmt::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;
use rayon::prelude::*;

use mago_database::DatabaseReader;
use mago_hash::HashSet;
use mago_server::Server;

use crate::commands::show::Declaration;
use crate::commands::show::What;
use crate::commands::show::analyzed;
use crate::commands::show::declarations;
use crate::commands::show::listed;
use crate::commands::show::named;
use crate::commands::show::nearest;
use crate::config::Configuration;
use crate::error::Error;

/// Print whole files, of classes by their names or of paths.
#[derive(Parser, Debug)]
#[command(
    name = "read",
    about = "Print whole files, of classes by their names or of paths.",
    long_about = "Print each target's whole file, with its line numbers, once.\n\n\
                  A target is a path, or a name as `sharp show` takes it, as `Order` or `App.Shop.Order`."
)]
pub struct ReadCommand {
    /// Class names and file paths.
    #[arg(required = true, value_name = "TARGET")]
    pub targets: Vec<String>,

    /// Print each file's path alone, one per line.
    #[arg(long)]
    pub paths: bool,
}

impl ReadCommand {
    /// Prints the whole file of each target, or with `--paths` its path, each file once. It writes nothing.
    ///
    /// # Errors
    ///
    /// Returns the error of loading or analyzing the project, or of reading a file.
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let root = configuration.source.workspace.clone();
        let paths: Vec<Option<PathBuf>> = self.targets.iter().map(|target| path_of(&root, target)).collect();
        // A read of paths alone compiles nothing.
        let server =
            if paths.iter().any(Option::is_none) { Some(analyzed(configuration, color_choice)?) } else { None };

        let mut exit = ExitCode::SUCCESS;
        let mut files = Vec::new();
        for (target, path) in self.targets.iter().zip(paths) {
            if let Some(path) = path {
                files.push(path);
            } else if let Some(server) = &server {
                match declaration(server, target) {
                    Ok(declaration) => {
                        let file = server.database().get(&declaration.span.file_id)?;
                        files.push(root.join(String::from_utf8_lossy(&file.name).as_ref()));
                    }
                    Err(refused) => {
                        eprintln!("error: {refused}");
                        exit = ExitCode::FAILURE;
                    }
                }
            }
        }
        if self.paths {
            for (_, name) in each_once(&root, files) {
                println!("{name}");
            }
        } else {
            print!("{}", whole(&root, files)?);
        }
        // The process ends here, so the analysis is left for the system to free.
        std::mem::forget(server);

        Ok(exit)
    }
}

/// The file `target` is the path of, from the current folder or else from the project's root.
fn path_of(root: &Path, target: &str) -> Option<PathBuf> {
    let path = PathBuf::from(target);
    if path.is_file() {
        return path.canonicalize().ok();
    }

    Some(root.join(target)).filter(|path| path.is_file())
}

/// The one declaration `name` ends, a class before any member of the name.
pub(crate) fn declaration(server: &Server, name: &str) -> Result<Declaration, String> {
    let mut found = named(server, name);
    if found.iter().any(|declaration| matches!(declaration.what, What::Class(_))) {
        found.retain(|declaration| matches!(declaration.what, What::Class(_)));
    }
    if found.len() > 1 {
        let names = found.iter().map(|declaration| declaration.name.clone()).collect::<Vec<_>>();

        return Err(format!("{} declarations end in `{name}`: {}.", names.len(), listed(&names)));
    }

    found.pop().ok_or_else(|| {
        let near = nearest(declarations(server, |_, _| true).map(|declaration| declaration.name), name);
        let near = if near.is_empty() { String::new() } else { format!(" The nearest names are {}.", listed(&near)) };

        format!("nothing is named `{name}`, and no file is at that path.{near}")
    })
}

/// Each of `files`, once, with its name from `root`.
fn each_once(root: &Path, files: Vec<PathBuf>) -> Vec<(PathBuf, String)> {
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut seen = HashSet::default();

    files
        .into_iter()
        .map(|file| file.canonicalize().unwrap_or(file))
        .filter(|file| seen.insert(file.clone()))
        .map(|file| {
            let name = file.strip_prefix(&canonical).unwrap_or(&file).display().to_string();

            (file, name)
        })
        .collect()
}

/// Each of `files`, once, whole, with its line numbers, under a header that names it from `root`.
pub(crate) fn whole(root: &Path, files: Vec<PathBuf>) -> Result<String, Error> {
    let read: Vec<Result<String, Error>> = each_once(root, files)
        .par_iter()
        .map(|(path, name)| {
            let contents =
                std::fs::read(path).map_err(|error| Error::Workspace(format!("{}: {error}", path.display())))?;
            let contents = String::from_utf8_lossy(&contents);
            let count = contents.lines().count();
            let mut shown = format!("=== {name} ({count} {}) ===\n", if count == 1 { "line" } else { "lines" });
            for (number, line) in (1..).zip(contents.lines()) {
                let _ = writeln!(shown, "{number}\t{line}");
            }

            Ok(shown)
        })
        .collect();

    read.into_iter().collect()
}
