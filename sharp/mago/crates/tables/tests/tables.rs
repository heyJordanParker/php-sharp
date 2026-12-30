//! Planted mistakes, each on a line that ends in the codes today's checker reports there.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::fs;
use std::path::Path;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_tables::Tables;

#[test]
fn every_planted_mistake_is_reported_and_nothing_else() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases");
    let mut paths: Vec<_> = fs::read_dir(cases).unwrap().map(|entry| entry.unwrap().path()).collect();
    paths.sort();

    let mut tables = Tables::default();
    let mut arena = LocalArena::new();
    let mut sources = Vec::new();
    let mut expected = Vec::new();
    for path in paths {
        // A case's name writes the folders of its path with `.`, as `app.Admin.Web.case` is `app/Admin/Web.sharp`.
        let name = format!("{}.sharp", path.file_stem().unwrap().to_str().unwrap().replace('.', "/"));
        let source = fs::read_to_string(&path).unwrap();
        for (number, line) in source.lines().enumerate() {
            if let Some((_, codes)) = line.split_once("// expect: ") {
                expected.extend(codes.split(", ").map(|code| format!("{name}:{} {code}", number + 1)));
            }
        }
        tables.read(&arena, &File::ephemeral(name.clone().into_bytes().into(), source.clone().into_bytes().into()));
        arena.reset();
        sources.push((name, source));
    }

    let report = mago_tables::check::check(&mut tables);
    let mut reported: Vec<_> = report
        .found
        .iter()
        .map(|found| {
            let (name, source) = &sources[found.file as usize];
            let at = tables.files[found.file as usize][found.row as usize].at as usize;
            let line = source.as_bytes()[..at].split(|&byte| byte == b'\n').count();
            format!("{name}:{line} {}", found.code)
        })
        .collect();

    reported.sort();
    expected.sort();
    assert_eq!(reported, expected);
}
