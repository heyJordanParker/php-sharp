//! Reads every `.sharp` file under the folders it is given into one set of rows, and prints how many it holds.

use std::path::Path;
use std::path::PathBuf;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_tables::Tables;
use mimalloc::MiMalloc;

#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

fn main() -> std::io::Result<()> {
    // The first folder declares what PHP has, and the rest are the program.
    let mut paths = Vec::new();
    let mut declared = 0;
    for (number, folder) in std::env::args_os().skip(1).enumerate() {
        let extension = if number == 0 { "php" } else { "sharp" };
        let start = paths.len();
        find(Path::new(&folder), extension, &mut paths)?;
        paths[start..].sort();
        if number == 0 {
            declared = paths.len();
        }
    }

    if std::env::var_os("TABLES_PRELUDE").is_some() {
        let prelude = mago_prelude::Prelude::decode(mago_prelude::ENCODED).expect("the embedded prelude decodes");
        println!("{} symbols", prelude.metadata.function_likes.len());
    }

    let mut tables = Tables::default();
    let mut arena = LocalArena::new();
    let mut lines = 0;
    for path in &paths {
        let contents = std::fs::read(path)?;
        lines += contents.iter().filter(|&&byte| byte == b'\n').count();
        let name = path.as_os_str().as_encoded_bytes().to_vec();
        tables.read(&arena, &File::ephemeral(name.into(), contents.into()));
        arena.reset();
    }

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

    let report = mago_tables::check::check(&mut tables, declared as u32);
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
    // The first errors of the named code, with the line each one stands on.
    if let Some(wanted) = std::env::var_os("TABLES_SHOW") {
        for found in report.found.iter().filter(|found| *found.code == *wanted).take(8) {
            let path = &paths[found.file as usize];
            let at = tables.files[found.file as usize][found.row as usize].at as usize;
            let contents = std::fs::read(path)?;
            let before = &contents[..at.min(contents.len())];
            let start = before.iter().rposition(|&byte| byte == b'\n').map_or(0, |end| end + 1);
            let end =
                contents[start..].iter().position(|&byte| byte == b'\n').map_or(contents.len(), |end| start + end);
            println!(
                "{}:{} [{}] {}",
                path.display(),
                before.iter().filter(|&&byte| byte == b'\n').count() + 1,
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

fn find(folder: &Path, wanted: &str, paths: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            find(&path, wanted, paths)?;
        } else if path.extension().is_some_and(|extension| extension == wanted) {
            paths.push(path);
        }
    }

    Ok(())
}
