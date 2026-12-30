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
    let mut paths = Vec::new();
    for folder in std::env::args_os().skip(1) {
        find(Path::new(&folder), &mut paths)?;
    }
    paths.sort();

    let mut tables = Tables::default();
    let mut arena = LocalArena::new();
    let mut lines = 0;
    for path in paths {
        let contents = std::fs::read(&path)?;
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

    let report = mago_tables::check::check(&mut tables);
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
    if std::env::var_os("TABLES_UNKNOWN").is_some() {
        println!("{:?}", report.why);
    }

    Ok(())
}

fn find(folder: &Path, paths: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            find(&path, paths)?;
        } else if path.extension().is_some_and(|extension| extension == "sharp") {
            paths.push(path);
        }
    }

    Ok(())
}
