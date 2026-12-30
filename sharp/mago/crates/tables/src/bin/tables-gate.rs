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

    println!(
        "{} files, {lines} lines, {} rows, {} declarations, {} names",
        tables.files,
        tables.rows.len(),
        tables.declarations.len(),
        tables.names.len()
    );

    let mut kinds = std::collections::BTreeMap::new();
    for row in &tables.rows {
        *kinds.entry(format!("{:?}", row.kind)).or_insert(0usize) += 1;
    }
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
    println!("{:?}", &kinds[..kinds.len().min(30)]);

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
