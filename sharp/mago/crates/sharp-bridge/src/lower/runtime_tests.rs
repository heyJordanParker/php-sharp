//! The type each runtime test reads, as the check over flat tables answers it, which compiling writes into the
//! compiled program.

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_hash::HashMap;
use mago_syntax::dialect::Dialect;
use mago_tables::Encoded;
use mago_tables::Tables;
use mago_tables::check::load::Plain;

use super::types::RuntimeTests;

/// The types the runtime tests of each PHP# file of `files` read, by where each test writes its type.
///
/// `files` are every file of the project, since a type one file writes may be another's, `rows` gives the rows of one as
/// [`Tables::encode`] does, `known` the answers kept of one that still hold once `rows` gave every file's, and `plain`
/// is the plain PHP they reach. Only the bodies of the files without kept answers are checked, and the result holds
/// every PHP# file's.
pub fn runtime_tests<'files>(
    files: impl IntoIterator<Item = &'files File>,
    rows: impl Fn(&File) -> Option<Encoded>,
    known: impl Fn(&File) -> Option<RuntimeTests>,
    plain: &dyn Plain,
) -> HashMap<FileId, RuntimeTests> {
    let mut files: Vec<&File> =
        files.into_iter().filter(|file| file.file_type != FileType::Builtin && Dialect::of(file).is_sharp()).collect();
    files.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    let rows: Vec<Option<Encoded>> = files.iter().map(|file| rows(file)).collect();
    let mut tests: HashMap<FileId, RuntimeTests> =
        files.iter().filter_map(|file| Some((file.id, known(file)?))).collect();
    let wanted: Vec<bool> = files.iter().map(|file| !tests.contains_key(&file.id)).collect();
    if !wanted.contains(&true) {
        return tests;
    }
    let mut tables = Tables::default();
    let mut arena = LocalArena::new();
    // Where each row of each file stands, which its rows don't hold.
    let mut spans = Vec::with_capacity(files.len());
    for ((file, rows), &wanted) in files.iter().zip(&rows).zip(&wanted) {
        let read = |rows: &Encoded| tables.append(&file.name, if wanted { &rows.whole } else { &rows.declared });
        if !rows.as_ref().is_some_and(read) {
            tables.read(&arena, file);
            arena.reset();
        }
        spans.push(tables.spans());
    }

    // A file with no test has answers too: none.
    for (file, _) in files.iter().zip(&wanted).filter(|&(_, &wanted)| wanted) {
        tests.insert(file.id, RuntimeTests::default());
    }
    mago_tables::check::answers(&mut tables, plain, &wanted, &mut |number, answers, classes| {
        if answers.tested.is_empty() && answers.only_null.is_empty() {
            return;
        }
        let file = files[number as usize];
        let spans = &spans[number as usize];
        let span = |row: u32| spans[row as usize];
        let name = |class: u32| classes.tables.names.text(classes.declarations.classes[class as usize].name).to_vec();
        let read = RuntimeTests {
            texts: answers.tested.iter().map(|&(row, of)| (span(row), classes.spelled(of))).collect(),
            only_null: answers.only_null.iter().map(|&row| span(row)).collect(),
            bounds: answers
                .bounds
                .iter()
                .map(|(row, bound)| (span(*row), bound.iter().map(|&class| name(class)).collect()))
                .collect(),
        };
        tests.insert(file.id, read);
    });

    tests
}
