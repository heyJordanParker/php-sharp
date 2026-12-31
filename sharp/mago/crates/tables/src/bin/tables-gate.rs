//! Reads every `.sharp` file under the folders it is given into one set of rows, and prints how many it holds.

#![allow(clippy::print_stdout, clippy::use_debug, reason = "a measuring tool prints what it measured")]

use std::path::Path;
use std::path::PathBuf;

use mago_allocator::LocalArena;
use mago_codex::metadata::CodebaseMetadata;
use mago_composer::autoload::Autoload;
use mago_composer::autoload::vendor_folder;
use mago_database::Database;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_tables::Tables;
use mago_tables::check::load::Plain;
use mimalloc::MiMalloc;

#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

fn main() -> std::io::Result<()> {
    let mut paths = Vec::new();
    let mut names = mago_hash::HashMap::default();
    for folder in std::env::args_os().skip(1) {
        let found = paths.len();
        find(Path::new(&folder), "sharp", &mut paths)?;
        for path in &paths[found..] {
            let name = path.strip_prefix(&folder).unwrap_or(path);
            names.insert(path.clone(), name.as_os_str().as_encoded_bytes().to_vec());
        }
    }
    paths.sort();
    // The first folder is the project, whose `vendor` holds its packages.
    let project = std::env::args_os().nth(1).map(PathBuf::from).unwrap_or_default();
    let autoload = vendor_folder(&project).and_then(|vendor| Autoload::read(&vendor)).map_err(std::io::Error::other)?;

    // What each part of the prelude costs, decoded alone.
    if let Ok(part) = std::env::var("TABLES_PRELUDE") {
        let bytes = mago_prelude::ENCODED;
        let count = match part.as_str() {
            "database" => mago_prelude::Prelude::decode_database(bytes).map(|_database| 0).ok(),
            "metadata" => bincode::serde::decode_from_slice::<(Database<'static>, CodebaseMetadata), _>(
                bytes,
                bincode::config::standard(),
            )
            .ok()
            .map(|((_, metadata), _)| metadata.function_likes.len()),
            "entries" => mago_codex::metadata::decode_part::<CodebaseMetadata>(mago_prelude::ENCODED_ENTRIES)
                .ok()
                .map(|metadata| metadata.function_likes.len()),
            "all" => mago_prelude::Prelude::decode(bytes).ok().map(|prelude| prelude.metadata.function_likes.len()),
            _ => None,
        };
        println!("{part} {count:?}");
        return Ok(());
    }

    let manifest = std::fs::read_to_string(project.join("composer.json")).unwrap_or_default();
    let mut tables = Tables::default();
    tables.library = manifest.replace(' ', "").contains(r#""type":"library""#);
    let mut arena = LocalArena::new();
    let mut lines = 0;
    for path in &paths {
        let contents = std::fs::read(path)?;
        lines += contents.split(|&byte| byte == b'\n').count() - 1;
        let name = names.get(path).cloned().unwrap_or_default();
        tables.read(&arena, &File::ephemeral(name.into(), contents.into()));
        arena.reset();
    }

    // The check reads no syntax tree of the files read above, so their arena goes before it starts.
    drop(arena);
    let mut arena = LocalArena::new();

    if std::env::var_os("TABLES_DUMP").is_some() {
        for rows in &tables.files {
            let mut ends: Vec<u32> = Vec::new();
            for (number, row) in rows.iter().enumerate() {
                ends.retain(|&end| end > number as u32);
                println!(
                    "{}{:?} {}",
                    " ".repeat(ends.len()),
                    row.kind,
                    String::from_utf8_lossy(tables.names.text(row.name))
                );
                ends.push(row.end);
            }
        }
    }

    println!(
        "{} files, {lines} lines, {} rows, {} declarations, {} names",
        tables.files.len(),
        tables.files.iter().map(|rows| rows.len()).sum::<usize>(),
        tables.declarations.len(),
        tables.names.len()
    );

    let report = mago_tables::check::check(&mut tables, &Packages(autoload, project));
    println!(
        "{} bodies, {} expressions, {} of unknown type, {} types, {} errors",
        report.bodies,
        report.expressions,
        report.unknown,
        report.types,
        report.found.len()
    );
    let mut codes = std::collections::BTreeMap::new();
    for found in &report.found {
        *codes.entry(found.code).or_insert(0usize) += 1;
    }
    println!("{codes:?}");
    // Every error as `path:line code`, to set beside today's check.
    if std::env::var_os("TABLES_LINES").is_some() {
        for found in &report.found {
            let path = &paths[found.file as usize];
            let contents = std::fs::read(path)?;
            let at = offset(&mut arena, path, &contents, found.row);
            let line = contents[..at.min(contents.len())].split(|&byte| byte == b'\n').count();
            println!("@{}:{line} {}", path.display(), found.code);
        }
    }

    // The first errors of the named code, with the line each one stands on.
    if let Some(wanted) = std::env::var_os("TABLES_SHOW") {
        for found in report.found.iter().filter(|found| *found.code == *wanted).take(8) {
            let path = &paths[found.file as usize];
            let contents = std::fs::read(path)?;
            let at = offset(&mut arena, path, &contents, found.row);
            let before = &contents[..at.min(contents.len())];
            let start = before.iter().rposition(|&byte| byte == b'\n').map_or(0, |end| end + 1);
            let end =
                contents[start..].iter().position(|&byte| byte == b'\n').map_or(contents.len(), |end| start + end);
            println!(
                "{}:{} [{}] {}",
                path.display(),
                before.split(|&byte| byte == b'\n').count(),
                found.note,
                String::from_utf8_lossy(&contents[start..end]).trim()
            );
        }
    }
    if std::env::var_os("TABLES_UNKNOWN").is_some() {
        println!("{:?}", report.why);
    }

    Ok(())
}

/// The offset of the row `row` in a file holding `contents`, read again.
fn offset(arena: &mut LocalArena, path: &Path, contents: &[u8], row: u32) -> usize {
    let mut one = Tables::default();
    // The name's extension says which language the file is in.
    let name = path.as_os_str().as_encoded_bytes().to_vec();
    one.read(arena, &File::ephemeral(name.into(), contents.to_vec().into()));
    arena.reset();

    one.offsets[row as usize] as usize
}

/// The plain PHP Composer's autoload maps lead to.
struct Packages(Option<Autoload>, PathBuf);

impl Plain for Packages {
    fn class(&self, full: &[u8]) -> Option<File> {
        read(&self.0.as_ref()?.locate(full)?)
    }

    fn functions(&self) -> Vec<File> {
        self.0.iter().flat_map(Autoload::files).filter_map(|path| read(path)).collect()
    }

    fn holders(&self, namespace: &[u8]) -> Vec<Vec<u8>> {
        self.0.iter().flat_map(|autoload| autoload.folders_of(namespace)).collect()
    }

    fn project_files(&self) -> Vec<File> {
        let mut found = Vec::new();
        for folder in ["app", "tests"] {
            // A folder a project doesn't have holds no file.
            let _ = find(&self.1.join(folder), "php", &mut found);
        }

        found.iter().filter_map(|path| read(path)).collect()
    }
}

fn read(path: &Path) -> Option<File> {
    let contents = std::fs::read(path).ok()?;
    let name = path.as_os_str().as_encoded_bytes().to_vec();

    Some(File::new(name.into(), FileType::Vendored, Some(path.to_path_buf()), contents.into()))
}

fn find(folder: &Path, kind: &str, paths: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            find(&path, kind, paths)?;
        } else if path.extension().is_some_and(|extension| extension == kind) {
            paths.push(path);
        }
    }

    Ok(())
}
