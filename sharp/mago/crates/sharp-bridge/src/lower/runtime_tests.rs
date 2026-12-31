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
/// `files` are every file of the project, since a type one file writes may be another's, and `plain` is the plain PHP
/// they reach. `read` gives the rows of a file that was already read, alone, and any other file is parsed here.
pub fn runtime_tests<'files>(
    files: impl IntoIterator<Item = &'files File>,
    read: impl Fn(&File) -> Option<&'files Tables>,
    plain: &dyn Plain,
) -> HashMap<FileId, RuntimeTests> {
    let mut files: Vec<&File> =
        files.into_iter().filter(|file| file.file_type != FileType::Builtin && Dialect::of(file).is_sharp()).collect();
    files.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    let mut tables = Tables::default();
    let mut arena = LocalArena::new();
    let read: Vec<Read<'_>> = files
        .iter()
        .map(|&file| {
            read(file).map(Read::Already).unwrap_or_else(|| {
                let mut one = Tables::default();
                one.read(&arena, file);
                arena.reset();

                Read::Here(Box::new(one))
            })
        })
        .collect();
    for one in &read {
        tables.append(one.rows());
    }

    let mut tests: HashMap<FileId, RuntimeTests> = HashMap::default();
    mago_tables::check::check(&mut tables, plain, &mut |number, answers, classes| {
        if answers.tested.is_empty() && answers.only_null.is_empty() {
            return;
        }
        let file = files[number as usize];
        let spans = read[number as usize].rows().spans();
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

/// The rows of one file alone, read before the check or for it.
enum Read<'files> {
    Already(&'files Tables),
    Here(Box<Tables>),
}

impl Read<'_> {
    fn rows(&self) -> &Tables {
        match self {
            Self::Already(rows) => rows,
            Self::Here(rows) => rows,
        }
    }
}
