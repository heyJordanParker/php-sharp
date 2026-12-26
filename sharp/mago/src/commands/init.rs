//! `sharp init`, spec section 35: moves a `composer.json` project to a `sharp.toml`, once.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;
use std::process::ExitCode;

use clap::Parser;
use serde_json::Value;

use mago_allocator::LocalArena;
use mago_codex::scanner::scan_program;
use mago_composer::autoload::vendor_folder;
use mago_database::file::File;
use mago_database::project;
use mago_database::project::Moved;
use mago_names::resolver::NameResolver;
use mago_packages::lock::Lock;
use mago_packages::lock::Package;
use mago_syntax::parser::parse_file;

use crate::consts::VERSION;

/// Moves the project in the current folder from its `composer.json` to a `sharp.toml`, once.
#[derive(Parser, Debug)]
pub struct InitCommand;

impl InitCommand {
    /// Moves the `composer.json` project in `workspace`, or exits 1 and writes nothing when it has a `sharp.toml`, has no
    /// `composer.json`, or holds what can't move. PHP# files outside `app/` and `tests/` move first, as `sharp format`
    /// moves them.
    pub fn execute(&self, workspace: &Path) -> ExitCode {
        match moved(workspace) {
            Ok(done) => {
                println!(
                    "Moved composer.json to sharp.toml: {}, {}.",
                    counted(done.packages, "package"),
                    counted(done.folders.len(), "folder")
                );
                for line in &done.left_out {
                    println!("{line}");
                }

                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("error: {error}");

                ExitCode::FAILURE
            }
        }
    }
}

fn counted(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

fn moved(workspace: &Path) -> Result<Moved, String> {
    if workspace.join(project::FILE).exists() {
        return Err(format!("{} already holds a sharp.toml.", workspace.display()));
    }
    // A composer.json that can't move is refused before `format` changes a file.
    json(&workspace.join("composer.json"))?.ok_or_else(|| "composer.json could not be read.".to_owned())?;
    if holds_php_sharp_outside(workspace) {
        let sharp = std::env::current_exe().map_err(|error| format!("sharp can't find its own path: {error}"))?;
        let formatted =
            mago_database::process::status(Command::new(sharp).args(["format", "--for-init"]).current_dir(workspace))
                .map_err(|error| format!("sharp format could not run: {error}"))?;
        if !formatted.success() {
            return Err("sharp format could not move the PHP# files into app/.".to_owned());
        }
    }
    let composer = json(&workspace.join("composer.json"))?.ok_or_else(|| "composer.json is gone.".to_owned())?;
    let lock = json(&workspace.join("composer.lock"))?;
    let vendor = vendor_folder(workspace).map_err(|error| error.to_string())?;
    let done = project::init(workspace, &composer, lock.as_ref(), VERSION, &holds_class)?;
    for (folder, _) in &done.folders {
        if workspace.join(folder).join("composer.json").exists() {
            return Err(format!(
                "{folder}/composer.json is there already, so {folder}/ can't become a package of the project."
            ));
        }
    }

    let written = |path: &Path, text: String| {
        std::fs::write(path, text).map_err(|error| format!("{} could not be written: {error}", path.display()))
    };
    let pretty =
        |value: &Value| serde_json::to_string_pretty(value).map(|text| text + "\n").map_err(|error| error.to_string());
    for (folder, manifest) in &done.folders {
        written(&workspace.join(folder).join("composer.json"), pretty(manifest)?)?;
    }
    if !done.locked.is_empty() {
        let packages = done.locked.iter().map(|locked| Package {
            target: Default::default(),
            name: locked.name.clone(),
            version: locked.version.clone(),
            channel: None,
            features: if locked.test { vec!["test".to_owned()] } else { Vec::new() },
            url: String::new(),
            h1: String::new(),
            alias: None,
            require: BTreeMap::new(),
            replace: BTreeMap::new(),
            provide: BTreeMap::new(),
            conflict: BTreeMap::new(),
        });
        let text = Lock::new(packages.collect()).text().map_err(|error| error.to_string())?;
        written(&workspace.join(project::LOCK), text)?;
    }
    written(&workspace.join(project::FILE), done.sharp_toml.clone())?;
    let removed = |path: &Path, result: std::io::Result<()>| match result {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{} could not be deleted: {error}", path.display()))
        }
        _ => Ok(()),
    };
    let composer_json = workspace.join("composer.json");
    match &done.composer_json {
        Some(kept) => written(&composer_json, pretty(kept)?)?,
        None => removed(&composer_json, std::fs::remove_file(&composer_json))?,
    }
    let lock = workspace.join("composer.lock");
    removed(&lock, std::fs::remove_file(&lock))?;
    if vendor != workspace && vendor.starts_with(workspace) {
        removed(&vendor, std::fs::remove_dir_all(&vendor))?;
    }

    Ok(done)
}

/// The JSON the file at `path` holds, or none when there is no file.
fn json(path: &Path) -> Result<Option<Value>, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match std::fs::read(path) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map(Some).map_err(|error| format!("{name} could not be parsed: {error}"))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{name} could not be read: {error}")),
    }
}

/// Each file at or under `path`, without the folders that hold installed or built files.
fn files_under(path: &Path) -> Vec<std::path::PathBuf> {
    let mut pending = vec![path.to_path_buf()];
    let mut files = Vec::new();
    while let Some(next) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            files.push(next);
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !["vendor", "node_modules", ".sharp", ".git"].iter().any(|skipped| name == OsStr::new(skipped)) {
                pending.push(entry.path());
            }
        }
    }

    files
}

fn holds_php_sharp_outside(workspace: &Path) -> bool {
    files_under(workspace).iter().any(|file| {
        file.extension() == Some(OsStr::new("sharp"))
            && !file.starts_with(workspace.join("app"))
            && !file.starts_with(workspace.join("tests"))
    })
}

/// Whether a PHP or PHP# file at or under `path` declares a class, an interface, a trait or an enum.
fn holds_class(path: &Path) -> bool {
    files_under(path).iter().any(|path| {
        let php = path.extension().is_some_and(|extension| ["php", "inc", "sharp"].iter().any(|one| extension == *one));
        let Some(contents) = php.then(|| std::fs::read(path).ok()).flatten() else {
            return false;
        };
        let file = File::ephemeral(path.to_string_lossy().into_owned().into_bytes().into(), contents.into());
        let arena = LocalArena::new();
        let program = parse_file(&arena, &file);
        let names = NameResolver::new(&arena).resolve(program);
        let metadata = scan_program(&arena, &file, program, &names, Default::default());

        metadata.class_likes.values().any(|class| !class.original_name.as_bytes().starts_with(b"{"))
    })
}
