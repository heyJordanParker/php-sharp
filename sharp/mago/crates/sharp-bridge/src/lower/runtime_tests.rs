//! The type each runtime test reads, as the check over flat tables answers it, which compiling writes into the
//! compiled program.

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_hash::HashMap;
use mago_syntax::dialect::Dialect;
use mago_tables::Tables;
use mago_tables::check::load::Plain;

use super::types::RuntimeTests;

/// The types the runtime tests of each PHP# file of `files` read, by where each test writes its type.
///
/// `files` are every file of the project, since a type one file writes may be another's, and `plain` is the plain PHP they reach.
pub fn runtime_tests<'files>(
    files: impl IntoIterator<Item = &'files File>,
    plain: &dyn Plain,
) -> HashMap<FileId, RuntimeTests> {
    let mut files: Vec<&File> =
        files.into_iter().filter(|file| file.file_type != FileType::Builtin && Dialect::of(file).is_sharp()).collect();
    files.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    let mut tables = Tables::default();
    let mut arena = LocalArena::new();
    for file in &files {
        tables.read(&arena, file);
        arena.reset();
    }

    let mut tests: HashMap<FileId, RuntimeTests> = HashMap::default();
    mago_tables::check::check(&mut tables, plain, &mut |number, answers, classes| {
        if answers.tested.is_empty() {
            return;
        }
        let file = files[number as usize];
        let spans = Tables::spans(&arena, &file.name, file.contents());
        let read = answers.tested.iter().map(|&(row, of)| (spans[row as usize], classes.spelled(of))).collect();
        tests.insert(file.id, read);
    });

    tests
}
