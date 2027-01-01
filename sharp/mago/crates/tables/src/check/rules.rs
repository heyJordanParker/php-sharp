//! The rules of `sharp/mago/rules`, which are PHP#, run over each file of the project.
//!
//! `sharp/bin/build-mago` compiles them to one object with one exported entry and links it, so they are part of the
//! check. A rule reads the rows of the file it checks through the functions below, which it declares in
//! `rules/app/Rows.php`, and holds a row as its number.

use std::cell::RefCell;

use mago_hash::HashMap;

use crate::Name;
use crate::Row;
use crate::Tables;

use super::Checker;

/// The codes the rules report.
const CODES: [&str; 6] = [
    "constant-expectation",
    "imprecise-type",
    "native-body-outside-library",
    "php-exception-name",
    "test-early-return",
    "test-without-expect",
];

#[cfg(sharp_rules)]
unsafe extern "C" {
    /// Runs the rules' `main` on the file [`CHECKED`] holds, and gives its exit code.
    safe fn sharp_rules() -> i32;
}

/// A check with no rules linked, which is the one that builds the compiler of the rules.
#[cfg(not(sharp_rules))]
fn sharp_rules() -> i32 {
    0
}

/// The file a run of the rules checks, and what it reports.
#[derive(Default)]
struct Checked {
    tables: Tables,
    /// The classes the project declares, by their full names.
    classes: HashMap<Name, u32>,
    /// The full name each file imports under a short one.
    imports: HashMap<(u32, Name), Name>,
    /// Whether the file is one of the standard library's.
    library: bool,
    file: usize,
    /// The bytes of the code being reported.
    code: Vec<u8>,
    found: Vec<(u32, &'static str)>,
}

thread_local! {
    static CHECKED: RefCell<Checked> = RefCell::default();
}

impl Checker<'_> {
    pub(super) fn written_rules(&mut self) {
        for file in 0..self.tables.files.len() as u32 {
            let library = self.library(file);
            CHECKED.with_borrow_mut(|checked| {
                checked.library = library;
                checked.imports = std::mem::take(&mut self.declarations.imports);
                checked.tables = std::mem::take(self.tables);
                checked.classes = std::mem::take(&mut self.declarations.by_name);
                checked.file = file as usize;
            });
            let code = sharp_rules();
            let found = CHECKED.with_borrow_mut(|checked| {
                *self.tables = std::mem::take(&mut checked.tables);
                self.declarations.by_name = std::mem::take(&mut checked.classes);
                self.declarations.imports = std::mem::take(&mut checked.imports);
                std::mem::take(&mut checked.found)
            });
            assert!(code == 0, "the rules of sharp/mago/rules ended with {code}");
            for (row, code) in found {
                self.found(code, crate::declarations::At { file, row });
            }
        }
    }
}

/// What `read` gives of the row `at`, or `otherwise` for a number no row has.
fn row<T>(at: i64, otherwise: T, read: impl FnOnce(&Tables, &Row) -> T) -> T {
    CHECKED.with_borrow(|checked| {
        let found = usize::try_from(at).ok().and_then(|at| checked.tables.files[checked.file].get(at));

        found.map_or(otherwise, |row| read(&checked.tables, row))
    })
}

/// The byte `place` of `text`, or -1 past its end.
fn byte(text: &[u8], place: i64) -> i64 {
    usize::try_from(place).ok().and_then(|place| text.get(place)).map_or(-1, |&byte| i64::from(byte))
}

/// How many rows the file has.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_rows() -> i64 {
    CHECKED.with_borrow(|checked| checked.tables.files[checked.file].len() as i64)
}

/// The number of the first row after the node `at`'s subtree.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_end(at: i64) -> i64 {
    row(at, 0, |_, row| i64::from(row.end))
}

/// The byte `place` of the name of the kind of the row `at`, or -1 past its end.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_kind_byte(at: i64, place: i64) -> i64 {
    row(at, -1, |_, row| {
        let kind: &'static str = row.kind.into();

        byte(kind.as_bytes(), place)
    })
}

/// The byte `place` of the name the row `at` holds, or -1 past its end.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_name_byte(at: i64, place: i64) -> i64 {
    row(at, -1, |tables, row| byte(tables.names.text(row.name), place))
}

/// 1 when the file is plain PHP, and 0 when it is PHP#.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_plain() -> i64 {
    CHECKED.with_borrow(|checked| i64::from(checked.tables.plain(checked.file as u32)))
}

/// 1 when the project declares a class of the name the row `at` holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_declared(at: i64) -> i64 {
    CHECKED.with_borrow(|checked| {
        let found = usize::try_from(at).ok().and_then(|at| checked.tables.files[checked.file].get(at));

        found.map_or(0, |row| i64::from(checked.classes.contains_key(&{ row.name })))
    })
}

/// 1 when the file is one of the standard library's, and 0 when it is not.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_library() -> i64 {
    CHECKED.with_borrow(|checked| i64::from(checked.library))
}

/// The byte `place` of the name the row `at` holds as its file imports it, or -1 past its end.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_imported_byte(at: i64, place: i64) -> i64 {
    CHECKED.with_borrow_mut(|checked| {
        let file = checked.file;
        let found = usize::try_from(at).ok().and_then(|at| checked.tables.files[file].get(at));
        let Some(full) = found.map(|row| row.name) else {
            return -1;
        };
        let text = checked.tables.names.text(full);
        let short = text.rsplit(|&byte| byte == b'\\').next().unwrap_or(text).to_vec();
        let short = checked.tables.names.intern(&short);
        let full = checked.imports.get(&(file as u32, short)).copied().unwrap_or(full);

        byte(checked.tables.names.text(full), place)
    })
}

/// Takes one byte of the code [`sharp_rules_report`] reports next.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_code(byte: i64) -> i64 {
    CHECKED.with_borrow_mut(|checked| checked.code.extend(u8::try_from(byte).ok()));

    byte
}

/// Reports the code taken so far at the row `at`, or -1 for a code no rule has.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_report(at: i64) -> i64 {
    CHECKED.with_borrow_mut(|checked| {
        let code = std::mem::take(&mut checked.code);
        let known = CODES.iter().find(|one| one.as_bytes() == code);
        match (u32::try_from(at), known) {
            (Ok(row), Some(&code)) => {
                checked.found.push((row, code));

                at
            }
            _ => -1,
        }
    })
}
