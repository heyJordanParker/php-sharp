//! `sharp debug rules` runs the rules of `sharp/mago/rules`, which are PHP#, over each method of the folder's files.
//!
//! `sharp/bin/build-mago --rules` compiles them to one object with one exported entry and links it into `sharp`, so they
//! run in this process. The check types a file, and then a rule reads the rows of the method it checks and their types,
//! the ones the check reads, through the functions below. It holds a row and a type as its number.

use std::cell::RefCell;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_syntax::cst::NodeKind;
use mago_tables::Row;
use mago_tables::Tables;
use mago_tables::check::load::Plain;
use mago_tables::types::Type;
use mago_tables::types::TypeId;

unsafe extern "C" {
    /// Runs the rules' `main` on the method [`CHECKED`] holds, and gives its exit code.
    safe fn sharp_rules() -> i32;
}

/// The method a run of the rules checks, and what it reports.
#[derive(Default)]
struct Checked {
    rows: Box<[Row]>,
    /// The type of each row that has one.
    row_types: Vec<TypeId>,
    /// Every type, by its number.
    types: Vec<Type>,
    /// The method's own row, the first of its subtree.
    first: usize,
    /// The bytes of the code being reported.
    code: Vec<u8>,
    found: Vec<(usize, Vec<u8>)>,
}

thread_local! {
    static CHECKED: RefCell<Checked> = RefCell::default();
}

/// What `read` gives of the row `row`, or 0 for a number no row has.
fn row(row: i64, read: impl FnOnce(&Row) -> i64) -> i64 {
    CHECKED.with_borrow(|checked| usize::try_from(row).ok().and_then(|row| checked.rows.get(row)).map_or(0, read))
}

/// What `read` gives of the type `of`, or 0 for a number no type has.
fn kept(of: i64, read: impl FnOnce(&Type) -> i64) -> i64 {
    CHECKED.with_borrow(|checked| usize::try_from(of).ok().and_then(|of| checked.types.get(of)).map_or(0, read))
}

/// The byte `place` of `name`, or -1 past its end.
fn byte(name: Option<String>, place: i64) -> i64 {
    let byte = name.and_then(|name| name.as_bytes().get(usize::try_from(place).ok()?).copied());

    byte.map_or(-1, i64::from)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_first() -> i64 {
    CHECKED.with_borrow(|checked| checked.first as i64)
}

/// The number of the first row after the node `at`'s subtree.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_end(at: i64) -> i64 {
    row(at, |row| i64::from(row.end))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_kind(at: i64) -> i64 {
    row(at, |row| row.kind as i64)
}

/// The byte `place` of the name of the kind of the row `at`, or -1 past its end.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_kind_byte(at: i64, place: i64) -> i64 {
    let kind: Option<NodeKind> = CHECKED.with_borrow(|checked| Some(checked.rows.get(usize::try_from(at).ok()?)?.kind));

    byte(kind.map(|kind| kind.to_string()), place)
}

/// The type of the row `at`, which is 0, `never`, where the row has none.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_type(at: i64) -> i64 {
    CHECKED.with_borrow(|checked| {
        let of = usize::try_from(at).ok().and_then(|at| checked.row_types.get(at));

        of.map_or(0, |&of| i64::from(of))
    })
}

/// The byte `place` of the name of the shape of the type `of`, or -1 past its end.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_shape_byte(of: i64, place: i64) -> i64 {
    let shape = CHECKED.with_borrow(|checked| Some(checked.types.get(usize::try_from(of).ok()?)?.shape));

    byte(shape.map(|shape| format!("{shape:?}")), place)
}

/// What tells the type `of` apart from another of its shape and arguments.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_key(of: i64) -> i64 {
    kept(of, |of| i64::from(of.key))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_argument_count(of: i64) -> i64 {
    kept(of, |of| of.arguments.len() as i64)
}

/// The type of the argument `place` of the type `of`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_argument(of: i64, place: i64) -> i64 {
    kept(of, |of| {
        usize::try_from(place).ok().and_then(|place| of.arguments.get(place)).map_or(0, |&one| i64::from(one))
    })
}

/// Takes one byte of the code [`sharp_rules_report`] reports next.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_code(byte: i64) -> i64 {
    CHECKED.with_borrow_mut(|checked| checked.code.extend(u8::try_from(byte).ok()));

    byte
}

/// Reports the code taken so far at the row `at`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_report(at: i64) -> i64 {
    CHECKED.with_borrow_mut(|checked| {
        let code = std::mem::take(&mut checked.code);
        checked.found.extend(usize::try_from(at).ok().map(|at| (at, code)));
    });

    at
}

/// `sharp debug rules`.
#[derive(Parser, Debug)]
pub struct RulesCommand {
    /// The folder whose `.sharp` files the rules check.
    #[arg(default_value = ".")]
    pub folder: PathBuf,
}

impl RulesCommand {
    pub fn execute(self) -> ExitCode {
        match check(&self.folder) {
            Ok(code) => code,
            Err(error) => {
                tracing::error!("{}: {error}", self.folder.display());

                ExitCode::FAILURE
            }
        }
    }
}

/// The rules check the folder's files alone, with no plain PHP beside them.
struct Alone;

impl Plain for Alone {
    fn class(&self, _full: &[u8]) -> Option<File> {
        None
    }

    fn functions(&self) -> Vec<File> {
        Vec::new()
    }

    fn holders(&self, _namespace: &[u8]) -> Vec<Vec<u8>> {
        Vec::new()
    }

    fn project_files(&self) -> Vec<File> {
        Vec::new()
    }
}

fn check(folder: &Path) -> std::io::Result<ExitCode> {
    let entries = std::fs::read_dir(folder)?.map(|entry| Ok(entry?.path()));
    let mut paths: Vec<PathBuf> = entries.collect::<std::io::Result<_>>()?;
    paths.retain(|path| path.extension().is_some_and(|extension| extension == "sharp"));
    paths.sort();

    let mut arena = LocalArena::new();
    let mut tables = Tables::default();
    let mut files = Vec::new();
    for path in paths {
        let name = path.file_name().unwrap_or_default().as_encoded_bytes().to_vec();
        let file = File::ephemeral(name.clone().into(), std::fs::read(&path)?.into());
        tables.read(&arena, &file);
        arena.reset();
        files.push((name, file));
    }

    // Each file's methods the rules report on, and what they report, by the file's number and the row.
    let mut found = Vec::new();
    let mut failed = None;
    mago_tables::check::check(&mut tables, &Alone, &mut |file, answers, classes| {
        let rows = &classes.tables.files[file as usize];
        CHECKED.with_borrow_mut(|checked| {
            checked.rows.clone_from(rows);
            checked.row_types = answers.types;
            checked.types.clone_from(&classes.types.all);
        });
        let methods = classes.tables.declarations.iter().filter(|one| one.file == file && one.kind == NodeKind::Method);
        for method in methods {
            CHECKED.with_borrow_mut(|checked| checked.first = method.row as usize);
            let code = sharp_rules();
            if code != 0 {
                failed = Some(code);
            }
            let reported = CHECKED.with_borrow_mut(|checked| std::mem::take(&mut checked.found));
            found.extend(reported.into_iter().map(|(at, code)| (file as usize, at, code)));
        }
    });
    if let Some(code) = failed {
        return Ok(u8::try_from(code).map_or(ExitCode::FAILURE, ExitCode::from));
    }

    found.sort();
    for (file, at, code) in &found {
        let Some((name, source)) = files.get(*file) else {
            continue;
        };
        let (start, _) = Tables::offset(&arena, name, source.contents(), *at as u32);
        let line = source.contents().iter().take(start).filter(|&&byte| byte == b'\n').count() + 1;
        report(name, line, code)?;
    }

    Ok(if found.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn report(name: &[u8], line: usize, code: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;

    let (name, code) = (String::from_utf8_lossy(name), String::from_utf8_lossy(code));

    writeln!(std::io::stdout(), "{name}:{line} {code}")
}
