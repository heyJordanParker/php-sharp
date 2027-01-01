//! `sharp read <target>...`: whole files, or their paths, of classes by their names or of paths.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;
use rayon::prelude::*;

use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_database::DatabaseReader;
use mago_hash::HashSet;
use mago_server::Server;
use mago_word::Word;
use mago_word::word;

use crate::commands::show::Declaration;
use crate::commands::show::What;
use crate::commands::show::analyzed;
use crate::commands::show::declarations;
use crate::commands::show::dotted;
use crate::commands::show::listed;
use crate::commands::show::named;
use crate::commands::show::namespaces;
use crate::commands::show::near;
use crate::commands::show::without_stubs;
use crate::config::Configuration;
use crate::error::Error;

/// Print whole files, of classes by their names or of paths.
#[derive(Parser, Debug)]
#[command(
    name = "read",
    about = "Print whole files, of classes by their names or of paths.",
    long_about = "Print each target's whole file, with its line numbers, once.\n\n\
                  A target is a path, or a name as `sharp show` takes it, as `Order` or `App.Shop.Order`, or a \
                  namespace, which is each of its files."
)]
pub struct ReadCommand {
    /// Class names, namespaces and file paths.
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
                match targets(server, target) {
                    Ok(found) => {
                        for declaration in found {
                            let file = server.database().get(&declaration.span.file_id)?;
                            files.push(root.join(String::from_utf8_lossy(&file.name).as_ref()));
                        }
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

/// The one declaration `name` ends, a class before any member of the name, or the member a class inherits by it.
pub(crate) fn declaration(server: &Server, name: &str) -> Result<Declaration, String> {
    let mut found = named(server, name);
    without_stubs(server, &mut found);
    if found.iter().any(|declaration| matches!(declaration.what, What::Class(_))) {
        found.retain(|declaration| matches!(declaration.what, What::Class(_)));
    }
    if found.len() > 1 {
        let names = found.iter().map(|declaration| declaration.name.clone()).collect::<Vec<_>>();

        return Err(format!("{} declarations end in `{name}`: {}.", names.len(), listed(&names)));
    }
    if let Some(found) = found.pop() {
        return Ok(found);
    }

    if let Some((owner, member)) = name.rsplit_once('.')
        && let Some(class) = class_named(server, owner)
    {
        return inherited(server, class, member).ok_or_else(|| {
            let mut members = members_of(class);
            members.extend(class.declaring_method_ids.values().filter_map(|method| {
                let owner = server.codebase().get_class_like(method.get_class_name())?;
                let method = server.codebase().get_method_by_id(method)?;
                let name = dotted(method.original_name.as_bytes());

                // What PHP# adds to a class, as its `parse`, stands where the class does.
                (method.span != owner.span && name != "__construct").then_some(name)
            }));
            let class = dotted(class.original_name.as_bytes());
            if members.is_empty() {
                return format!("`{class}` has no `{member}`, and no other member.");
            }

            format!("`{class}` has no `{member}`. Its members are {}.", listed(&Vec::from_iter(members)))
        });
    }

    let near = near(server, name);
    let near = if near.is_empty() { String::new() } else { format!(" The nearest names are {}.", listed(&near)) };

    Err(format!("nothing is named `{name}`, and no file is at that path.{near}"))
}

/// The one class `name` ends.
pub(crate) fn class_named<'s>(server: &'s Server, name: &str) -> Option<&'s ClassLikeMetadata> {
    let mut found = named(server, name);
    without_stubs(server, &mut found);
    let classes: Vec<Word> = found
        .into_iter()
        .filter_map(|declaration| match declaration.what {
            What::Class(class) => Some(class),
            _ => None,
        })
        .collect();
    let [class] = classes.as_slice() else {
        return None;
    };

    server.codebase().get_class_like(*class)
}

/// The names of the properties, constants and cases of `class`.
fn members_of(class: &ClassLikeMetadata) -> BTreeSet<String> {
    class
        .declaring_property_ids
        .keys()
        .chain(class.constants.keys())
        .chain(class.enum_cases.keys())
        .map(|name| dotted(name.as_bytes()).trim_start_matches('$').to_owned())
        .collect()
}

/// The declaration in a parent of the member `member` that `class` inherits.
fn inherited(server: &Server, class: &ClassLikeMetadata, member: &str) -> Option<Declaration> {
    let codebase = server.codebase();
    let span = codebase
        .get_declaring_method_class(class.name, word(member))
        .and_then(|owner| codebase.get_method(owner, word(member)))
        .map(|method| method.span)
        .or_else(|| {
            let property = codebase.get_declaring_property(class.name, word(format!("${member}")))?;

            property.span.or(property.name_span)
        })
        .or_else(|| class.constants.get(&word(member)).map(|constant| constant.span))?;
    let short = member.to_owned();

    declarations(server, move |_, declared| declared == span)
        .find(|declaration| declaration.name.rsplit('.').next().is_some_and(|name| name.eq_ignore_ascii_case(&short)))
}

/// The one namespace `name` ends, with its classes and functions, when nothing else has the name.
pub(crate) fn namespace_named(server: &Server, name: &str) -> Option<(String, Vec<Declaration>)> {
    if !named(server, name).is_empty() {
        return None;
    }
    let mut found = namespaces(server, name);

    if found.len() == 1 { found.pop_first() } else { None }
}

/// What `name` names: each class and function of a namespace, or else one declaration.
pub(crate) fn targets(server: &Server, name: &str) -> Result<Vec<Declaration>, String> {
    match namespace_named(server, name) {
        Some((_, held)) => Ok(held),
        None => declaration(server, name).map(|declaration| vec![declaration]),
    }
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
