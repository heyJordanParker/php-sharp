//! The type each runtime test reads, as the check over flat tables answers it, which compiling writes into the
//! compiled program.

use std::path::PathBuf;

use mago_allocator::LocalArena;
use mago_composer::autoload::Autoload;
use mago_composer::autoload::vendor_folder;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_hash::HashMap;
use mago_syntax::dialect::Dialect;
use mago_tables::Tables;
use mago_tables::project::Packages;

use super::types::RuntimeTests;

/// The types the runtime tests of each PHP# file of `files` read, by where each test writes its type. `files` are
/// every file of the project, since a type one file writes may be another's.
pub fn runtime_tests<'files>(files: impl IntoIterator<Item = &'files File>) -> HashMap<FileId, RuntimeTests> {
    let mut files: Vec<&File> =
        files.into_iter().filter(|file| file.file_type != FileType::Builtin && Dialect::of(file).is_sharp()).collect();
    files.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    // A workspace file's name is its path from the workspace.
    let workspace: PathBuf = files
        .iter()
        .find_map(|file| {
            let path = file.path.as_ref()?;
            let depth = file.name.split(|&byte| byte == b'/').count();

            (file.file_type == FileType::Host).then(|| path.ancestors().nth(depth).map(PathBuf::from))?
        })
        .unwrap_or_default();
    // A project with no `composer.json`, or one that can't be read, has no plain PHP to load.
    let autoload = vendor_folder(&workspace).ok().and_then(|vendor| Autoload::read(&vendor).ok()).flatten();

    let mut tables = Tables::default();
    let mut arena = LocalArena::new();
    for file in &files {
        tables.read(&arena, file);
        arena.reset();
    }

    let mut tests: HashMap<FileId, RuntimeTests> = HashMap::default();
    mago_tables::check::check(&mut tables, &Packages(autoload, workspace), &mut |number, answers, classes| {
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
