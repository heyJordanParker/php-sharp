//! `sharp debug rules` runs the rules of `sharp/mago/rules`, which are PHP#, over each method of the folder's files.
//!
//! `sharp/bin/build-mago --rules` compiles them to one object with one exported entry and links it into `sharp`, so they
//! run in this process. A rule reads the rows of the method it checks, which the check reads too, through the functions
//! below, and holds rows and kinds as their numbers.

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

unsafe extern "C" {
    /// Runs the rules' `main` on the method [`CHECKED`] holds, and gives its exit code.
    safe fn sharp_rules() -> i32;
}

/// The method a run of the rules checks, and what it reports.
#[derive(Default)]
struct Checked {
    rows: Box<[Row]>,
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
    let byte = kind.and_then(|kind| <&str>::from(kind).as_bytes().get(usize::try_from(place).ok()?).copied());

    byte.map_or(-1, i64::from)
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

fn check(folder: &Path) -> std::io::Result<ExitCode> {
    let mut paths: Vec<PathBuf> =
        std::fs::read_dir(folder)?.map(|entry| Ok(entry?.path())).collect::<std::io::Result<_>>()?;
    paths.retain(|path| path.extension().is_some_and(|extension| extension == "sharp"));
    paths.sort();

    let arena = LocalArena::new();
    let mut found = false;
    for path in paths {
        let name = path.file_name().unwrap_or_default().as_encoded_bytes().to_vec();
        let contents = std::fs::read(&path)?;
        let mut tables = Tables::default();
        tables.read(&arena, &File::ephemeral(name.clone().into(), contents.clone().into()));
        let rows = tables.files.pop().unwrap_or_default();
        for method in tables.declarations.iter().filter(|declaration| declaration.kind == NodeKind::Method) {
            CHECKED.with_borrow_mut(|checked| {
                checked.rows.clone_from(&rows);
                checked.first = method.row as usize;
            });
            let code = sharp_rules();
            if code != 0 {
                return Ok(u8::try_from(code).map_or(ExitCode::FAILURE, ExitCode::from));
            }
            for (at, code) in CHECKED.with_borrow_mut(|checked| std::mem::take(&mut checked.found)) {
                let (start, _) = tables.offsets.get(at).copied().unwrap_or_default();
                let line = contents.iter().take(start as usize).filter(|&&byte| byte == b'\n').count() + 1;
                report(&name, line, &code)?;
                found = true;
            }
        }
    }

    Ok(if found { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

fn report(name: &[u8], line: usize, code: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;

    let (name, code) = (String::from_utf8_lossy(name), String::from_utf8_lossy(code));

    writeln!(std::io::stdout(), "{name}:{line} {code}")
}
