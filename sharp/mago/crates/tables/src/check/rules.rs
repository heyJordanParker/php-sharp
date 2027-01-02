//! The rules of `sharp/mago/rules`, which are PHP#, run over each file of the project.
//!
//! `sharp/bin/build-mago` compiles them to one object with one exported entry and links it, so they are part of the
//! check. A rule reads the rows of the file it checks through the functions below, which it declares in
//! `rules/app/Rows.php`. It holds a row, its kind and a word its name is as numbers, which `rules/app/Kind.sharp`,
//! `Word.sharp` and `Code.sharp` name: a string would take a call for each of its bytes.

use std::cell::RefCell;

use mago_hash::HashMap;

use crate::Name;
use crate::Row;
use crate::Tables;

use super::Checker;

/// The codes the rules report, as `Code.sharp` numbers them from 1.
pub const CODES: [&str; 10] = [
    "constant-expectation",
    "imprecise-type",
    "native-body-outside-library",
    "php-exception-name",
    "test-early-return",
    "test-without-expect",
    "invalid-event",
    "missing-return-statement",
    "invalid-return-statement",
    "unevaluated-code",
];

/// The names a rule looks for, as `Word.sharp` numbers them from 1. PHP's exception names stand together at the end.
pub const WORDS: [&str; 33] = [
    "Any",
    "Object",
    "public",
    "override",
    "extern",
    "that",
    "require",
    "throws",
    "true",
    "Test",
    "Sharp\\Testing\\Expect",
    "void",
    "static",
    "abstract",
    "private",
    "protected",
    "never",
    "async",
    "int",
    "float",
    "string",
    "get",
    "ArithmeticError",
    "DivisionByZeroError",
    "Exception",
    "InvalidArgumentException",
    "JsonException",
    "LogicException",
    "OutOfRangeException",
    "RuntimeException",
    "UnderflowException",
    "UnexpectedValueException",
    "ValueError",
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
    /// The number of each of [`WORDS`] among the file's names.
    words: HashMap<Name, i64>,
    found: Vec<(u32, &'static str)>,
    /// The rows of the methods whose bodies the rules walked.
    walked: Vec<u32>,
}

thread_local! {
    static CHECKED: RefCell<Checked> = RefCell::default();
}

impl Checker<'_> {
    /// Runs the rules over each file, or each `wanted` one, as compiling asks: that run reports nothing, and walks
    /// every body itself for the answers, so what the rules say of them is dropped.
    pub(super) fn written_rules(&mut self, wanted: Option<&[bool]>) {
        let words: HashMap<Name, i64> =
            (1..).zip(WORDS).map(|(number, word)| (self.tables.names.intern(word.as_bytes()), number)).collect();
        CHECKED.with_borrow_mut(|checked| checked.words = words);
        for file in 0..self.tables.files.len() as u32 {
            if wanted.is_some_and(|wanted| !wanted[file as usize]) {
                continue;
            }
            let library = self.library(file);
            CHECKED.with_borrow_mut(|checked| {
                checked.library = library;
                checked.imports = std::mem::take(&mut self.declarations.imports);
                checked.tables = std::mem::take(self.tables);
                checked.classes = std::mem::take(&mut self.declarations.by_name);
                checked.file = file as usize;
            });
            let code = sharp_rules();
            let (found, walked) = CHECKED.with_borrow_mut(|checked| {
                *self.tables = std::mem::take(&mut checked.tables);
                self.declarations.by_name = std::mem::take(&mut checked.classes);
                self.declarations.imports = std::mem::take(&mut checked.imports);
                (std::mem::take(&mut checked.found), std::mem::take(&mut checked.walked))
            });
            assert!(code == 0, "the rules of sharp/mago/rules ended with {code}");
            if wanted.is_some() {
                continue;
            }
            self.report.walked += walked.len();
            self.walked.extend(walked.into_iter().map(|row| (file, row)));
            for (row, code) in found {
                self.found(code, crate::declarations::At { file, row });
            }
        }
    }
}

/// What `read` gives of the row `at`, or `otherwise` for a number no row has.
fn row<T>(at: i64, otherwise: T, read: impl FnOnce(&mut Checked, Row) -> T) -> T {
    CHECKED.with_borrow_mut(|checked| {
        let found = usize::try_from(at).ok().and_then(|at| checked.tables.files[checked.file].get(at)).copied();

        match found {
            Some(row) => read(checked, row),
            None => otherwise,
        }
    })
}

/// The part of the name `full` after its last `\`.
fn short(tables: &mut Tables, full: Name) -> Name {
    let text = tables.names.text(full);
    match text.iter().rposition(|&byte| byte == b'\\') {
        Some(at) => {
            let part = text[at + 1..].to_vec();
            tables.names.intern(&part)
        }
        None => full,
    }
}

/// The name `full` as the file the rules check imports it.
fn imported(checked: &mut Checked, full: Name) -> Name {
    let short = short(&mut checked.tables, full);

    checked.imports.get(&(checked.file as u32, short)).copied().unwrap_or(full)
}

/// The number of `name` among [`WORDS`], or 0.
fn word(checked: &Checked, name: Name) -> i64 {
    checked.words.get(&name).copied().unwrap_or(0)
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

/// The number of the kind of the row `at`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_kind(at: i64) -> i64 {
    row(at, -1, |_, row| row.kind as i64)
}

/// The word the name of the row `at` is.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_word(at: i64) -> i64 {
    row(at, 0, |checked, row| word(checked, row.name))
}

/// The word the part of the row's name after its last `\` is.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_short(at: i64) -> i64 {
    row(at, 0, |checked, row| {
        let short = short(&mut checked.tables, row.name);

        word(checked, short)
    })
}

/// 1 when the row's name has a `\`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_qualified(at: i64) -> i64 {
    row(at, 0, |checked, row| i64::from(checked.tables.names.text(row.name).contains(&b'\\')))
}

/// The word the row's name is as its file imports it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_imported(at: i64) -> i64 {
    row(at, 0, |checked, row| {
        let full = imported(checked, row.name);

        word(checked, full)
    })
}

/// 1 when the row's name, as its file imports it, is in `Sharp`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_of_sharp(at: i64) -> i64 {
    row(at, 0, |checked, row| {
        let full = imported(checked, row.name);

        i64::from(checked.tables.names.text(full).starts_with(b"Sharp\\"))
    })
}

/// 1 when the rows `one` and `other` hold the same name.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_named(one: i64, other: i64) -> i64 {
    let held = row(other, None, |_, row| Some(row.name));

    row(one, 0, |_, row| i64::from(held == Some(row.name)))
}

/// 1 when the file is one of the standard library's, and 0 when it is not.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_library() -> i64 {
    CHECKED.with_borrow(|checked| i64::from(checked.library))
}

/// 1 when the file is plain PHP, and 0 when it is PHP#.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_plain() -> i64 {
    CHECKED.with_borrow(|checked| i64::from(checked.tables.plain(checked.file as u32)))
}

/// 1 when the project declares a class of the name the row `at` holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_declared(at: i64) -> i64 {
    row(at, 0, |checked, row| i64::from(checked.classes.contains_key(&{ row.name })))
}

/// Says the rules walked the body of the method at the row `at`, or gives -1 for a number no row has.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_walked(at: i64) -> i64 {
    CHECKED.with_borrow_mut(|checked| match u32::try_from(at) {
        Ok(row) => {
            checked.walked.push(row);

            at
        }
        Err(_) => -1,
    })
}

/// Reports the code of the number `code` at the row `at`, or gives -1 for a number no code has.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rules_report(at: i64, code: i64) -> i64 {
    CHECKED.with_borrow_mut(|checked| {
        let known = usize::try_from(code - 1).ok().and_then(|number| CODES.get(number));
        match (u32::try_from(at), known) {
            (Ok(row), Some(&code)) => {
                checked.found.push((row, code));

                at
            }
            _ => -1,
        }
    })
}
