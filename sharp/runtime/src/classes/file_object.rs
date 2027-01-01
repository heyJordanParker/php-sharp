//! ext/spl's `SplFileObject` and `SplTempFileObject`. An object holds an open stream and the line it is at.

use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::c_void;

use super::directory::Held;
use super::directory::text;
use super::directory::thrown;
use super::reflection_class::passed;
use super::reflection_class::taken;
use crate::csv;
use crate::handlers;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Call;
use crate::names::Words;
use crate::resource::Resource;
use crate::stream;
use crate::value::Reference;
use crate::value::Table;

const DROP_NEW_LINE: i64 = 1;
const READ_AHEAD: i64 = 2;
const SKIP_EMPTY: i64 = 4;
const READ_CSV: i64 = 8;
const FLAGS: i64 = 15;

/// What a file object holds beside its path.
pub(super) struct Open {
    /// Whether it is a `SplTempFileObject`, whose name is a stream's and has no directory.
    pub(super) temporary: bool,
    stream: Resource,
    line: RefCell<Option<Vec<u8>>>,
    /// The fields of the line, where it was read as CSV.
    record: RefCell<Option<Mixed>>,
    at: Cell<i64>,
    flags: Cell<i64>,
    longest: Cell<i64>,
    dialect: Cell<Dialect>,
    /// Whether no `setCsvControl` has said how to escape.
    unescaped: Cell<bool>,
}

#[derive(Clone, Copy)]
struct Dialect {
    separator: u8,
    enclosure: u8,
    escape: Option<u8>,
}

impl Open {
    fn free(&self) {
        self.line.take();
        self.record.take();
    }

    fn has(&self, flag: i64) -> bool {
        self.flags.get() & flag != 0
    }

    fn eof(&self) -> bool {
        self.stream.with(|stream| stream.feof()).unwrap_or(true)
    }

    fn is_line_empty(&self) -> bool {
        let line = self.line.borrow();
        let line = line.as_deref().unwrap_or_default();

        line.is_empty() || (self.has(READ_CSV) && self.has(DROP_NEW_LINE) && matches!(line, b"\n" | b"\r\n"))
    }

    /// Reads the next line, counting `counted` lines for it, and answers whether one was left to read.
    fn read_counting(&self, name: &[u8], silent: bool, counted: i64, csv: bool) -> bool {
        self.free();
        if self.eof() {
            if !silent {
                cannot_read(name);
            }

            return false;
        }
        let longest = usize::try_from(self.longest.get()).unwrap_or(0);
        let read = self.stream.with(|stream| if longest > 0 { stream.line(longest) } else { stream.fgets() });
        let mut line = read.flatten().unwrap_or_default();
        if !csv && self.has(DROP_NEW_LINE) && line.ends_with(b"\n") {
            line.pop();
            if line.ends_with(b"\r") {
                line.pop();
            }
        }
        *self.line.borrow_mut() = Some(line);
        self.at.set(self.at.get() + counted);

        true
    }

    fn read(&self, name: &[u8], silent: bool, csv: bool) -> bool {
        let counted = i64::from(self.line.borrow().is_some());

        self.read_counting(name, silent, counted, csv)
    }

    /// Reads the next record, and gives its fields.
    fn read_record(&self, name: &[u8], dialect: Dialect, silent: bool) -> Option<Mixed> {
        loop {
            if !self.read(name, silent, true) {
                return None;
            }
            if !(self.has(SKIP_EMPTY) && self.is_line_empty()) {
                break;
            }
        }
        let first = self.line.borrow().clone().unwrap_or_default();
        let Dialect { separator, enclosure, escape } = dialect;
        let fields =
            self.stream.with(|stream| csv::record(first, separator, enclosure, escape, &mut || stream.fgets()))?;
        let fields = fields.into_iter().map(|field| field.map_or(Mixed::Null, text));
        let record = Mixed::Array(Array::list(fields));
        *self.record.borrow_mut() = Some(record.clone());

        Some(record)
    }

    /// Reads the next line as the flags say, through the `getCurrentLine` of a class that writes its own.
    fn read_once(&self, object: &Mixed, name: &[u8], silent: bool) -> bool {
        if self.has(READ_CSV) {
            return self.read_record(name, self.dialect.get(), silent).is_some();
        }
        let class = names::class_of(object, b"");
        let own = names::method_declared(&class, b"getCurrentLine").is_some_and(|method| {
            let built_in = [CLASS.name, TEMPORARY_CLASS.name];

            !built_in.iter().any(|class| method.declared_by.eq_ignore_ascii_case(class))
        });
        if !own {
            return self.read(name, silent, false);
        }
        if self.eof() {
            self.free();
            if !silent {
                cannot_read(name);
            }

            return false;
        }
        let read = names::invoke_method(b"getCurrentLine", vec![object.clone()], &class);
        if crate::throw::throwing() {
            return false;
        }
        let Mixed::String(line) = read else {
            let class = String::from_utf8_lossy(&class);
            let given = names::type_name(&read);
            let message = format!("{class}::getCurrentLine(): Return value must be of type string, {given} returned");
            thrown(b"typeerror", &message);

            return false;
        };
        if self.line.borrow().is_some() || self.record.borrow().is_some() {
            self.at.set(self.at.get() + 1);
        }
        self.free();
        *self.line.borrow_mut() = Some(line.to_vec());

        true
    }

    /// Reads the next line, past the empty ones where the flags say to.
    fn read_line(&self, object: &Mixed, name: &[u8], silent: bool) -> bool {
        let mut read = self.read_once(object, name, silent);
        while self.has(SKIP_EMPTY) && read && self.is_line_empty() {
            self.free();
            read = self.read_once(object, name, silent);
        }

        read
    }

    fn rewind(&self, object: &Mixed, name: &[u8]) -> bool {
        if !self.stream.with(stream::Stream::rewind).unwrap_or(false) {
            thrown(b"runtimeexception", &format!("Cannot rewind file {}", String::from_utf8_lossy(name)));

            return false;
        }
        self.free();
        self.at.set(0);
        if self.has(READ_AHEAD) {
            self.read_line(object, name, true);
        }

        true
    }

    /// PHP's function of the stream, called with the method's values after it.
    fn php(&self, function: &[u8], values: &[Mixed]) -> Mixed {
        called(function, Mixed::Resource(self.stream.clone()), values)
    }
}

/// PHP's function, called with the value and the others after it.
fn called(function: &[u8], first: Mixed, values: &[Mixed]) -> Mixed {
    // A program that names none of PHP's functions has not declared them.
    crate::library::declare();

    names::invoke_function(function, std::iter::once(first).chain(values.iter().cloned()).collect())
}

fn cannot_read(name: &[u8]) {
    thrown(b"runtimeexception", &format!("Cannot read from file {}", String::from_utf8_lossy(name)));
}

static FILE: Table = Table::built_in::<Held>();
static TEMPORARY: Table = Table::built_in::<Held>();

pub(super) static TABLES: [&Table; 2] = [&FILE, &TEMPORARY];

pub(crate) static CLASS: BuiltIn =
    BuiltIn { name: b"SplFileObject", table: &FILE, make: construct, methods: &[], statics: &[] };

pub(crate) static TEMPORARY_CLASS: BuiltIn =
    BuiltIn { name: b"SplTempFileObject", table: &TEMPORARY, make: construct_temporary, methods: &[], statics: &[] };

/// The methods both classes have beside `SplFileInfo`'s.
pub(crate) const METHODS: [(&[u8], Call); 31] = [
    (b"rewind", rewind),
    (b"eof", eof),
    (b"valid", valid),
    (b"fgets", fgets),
    (b"getCurrentLine", fgets),
    (b"current", current),
    (b"key", key),
    (b"next", next),
    (b"seek", seek),
    (b"setFlags", set_flags),
    (b"getFlags", get_flags),
    (b"setMaxLineLen", set_max_line_len),
    (b"getMaxLineLen", get_max_line_len),
    (b"hasChildren", has_children),
    (b"getChildren", get_children),
    (b"fgetcsv", fgetcsv),
    (b"fputcsv", fputcsv),
    (b"setCsvControl", set_csv_control),
    (b"getCsvControl", get_csv_control),
    (b"flock", flock),
    (b"fflush", fflush),
    (b"ftell", ftell),
    (b"fseek", fseek),
    (b"fgetc", fgetc),
    (b"fpassthru", fpassthru),
    (b"fscanf", fscanf),
    (b"fwrite", fwrite),
    (b"fread", fread),
    (b"fstat", fstat),
    (b"ftruncate", ftruncate),
    (b"__toString", to_string),
];

/// The string a value is, through `__toString` of an object.
fn string_of(value: &Mixed) -> Vec<u8> {
    match value {
        Mixed::String(written) => written.to_vec(),
        Mixed::Object(_) => {
            let class = names::class_of(value, b"");
            match names::invoke_method(b"__toString", vec![value.clone()], &class) {
                Mixed::String(written) => written.to_vec(),
                _ => Vec::new(),
            }
        }
        other => crate::mixed::text_of(other, &mut names::warn),
    }
}

fn int_of(values: &[Mixed], at: usize) -> i64 {
    match values.get(at) {
        Some(Mixed::Int(value)) => *value,
        Some(Mixed::Float(value)) => *value as i64,
        Some(Mixed::String(written)) => crate::number::intval(written, 10),
        other => i64::from(other.is_some_and(Mixed::to_bool)),
    }
}

/// The object of the file the path names, opened as `fopen` opens it.
fn opened(class: &str, table: &'static Table, path: Vec<u8>, mode: &[u8], context: Option<&Mixed>) -> Mixed {
    let temporary = std::ptr::eq(table, &raw const TEMPORARY);
    if path.is_empty() {
        return thrown(b"valueerror", "Path must not be empty");
    }
    if std::path::Path::new(&crate::file::local(&path)).is_dir() {
        return thrown(b"logicexception", "Cannot use SplFileObject with directories");
    }
    let mut why = String::new();
    let wrapped: &[u8] = if temporary && path.starts_with(b"php://temp") { b"php://temp" } else { &path };
    let stream = stream::fopen(wrapped, mode, &mut |said| {
        said.split_once("): ").map_or(said, |(_, why)| why).clone_into(&mut why);
    });
    let Some(mut stream) = stream else {
        let shown = String::from_utf8_lossy(&path);

        return thrown(b"runtimeexception", &format!("{class}::__construct({shown}): {why}"));
    };
    if let Some(Mixed::Resource(context)) = context {
        stream.context = Some(context.clone());
    }
    let open = Open {
        temporary,
        stream: Resource::new(stream),
        line: RefCell::new(None),
        record: RefCell::new(None),
        at: Cell::new(0),
        flags: Cell::new(0),
        longest: Cell::new(0),
        dialect: Cell::new(Dialect { separator: b',', enclosure: b'"', escape: Some(b'\\') }),
        unescaped: Cell::new(true),
    };

    Mixed::Object(Reference::built_in(table, Held::file(path, open)))
}

/// `new SplFileObject`, and what `openFile` gives.
pub(super) fn file(path: Vec<u8>, values: &[Mixed]) -> Mixed {
    let mode = values.first().map_or_else(|| b"r".to_vec(), string_of);

    opened("SplFileObject", &FILE, path, &mode, values.get(2))
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let path = values.first().map(string_of).unwrap_or_default();

    Words::new(file(path, values.get(1..).unwrap_or_default()))
}

unsafe extern "C" fn construct_temporary(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let path = match values.first() {
        None => b"php://temp".to_vec(),
        Some(_) => match int_of(&values, 0) {
            ..0 => b"php://memory".to_vec(),
            most => format!("php://temp/maxmemory:{most}").into_bytes(),
        },
    };

    Words::new(opened("SplTempFileObject", &TEMPORARY, path, b"wb", None))
}

/// Calls `answer` with the file, the object, its path and the values the call passes.
fn method(
    arguments: *const Words,
    count: usize,
    answer: impl FnOnce(&Open, &Mixed, &[u8], &[Mixed]) -> Mixed,
) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let Some((object @ Mixed::Object(reference), rest)) = values.split_first() else {
        panic!("a method of a file runs on its object");
    };
    let held = TABLES.iter().find_map(|table| reference.held_by::<Held>(table));
    let Some((path, open)) = held.and_then(Held::open) else {
        panic!("a method of a file runs on its object");
    };

    Words::new(answer(open, object, path, rest))
}

unsafe extern "C" fn rewind(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, object, name, _| {
        open.rewind(object, name);

        Mixed::Null
    })
}

unsafe extern "C" fn eof(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, _| Mixed::Bool(open.eof()))
}

unsafe extern "C" fn valid(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, _| {
        if open.has(READ_AHEAD) {
            return Mixed::Bool(open.line.borrow().is_some() || open.record.borrow().is_some());
        }

        Mixed::Bool(!open.eof())
    })
}

unsafe extern "C" fn fgets(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, name, _| {
        if !open.read_counting(name, false, 1, false) {
            return Mixed::Null;
        }

        text(open.line.borrow().clone().unwrap_or_default())
    })
}

unsafe extern "C" fn current(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, object, name, _| {
        if open.line.borrow().is_none() && open.record.borrow().is_none() {
            open.read_line(object, name, true);
        }
        let record = open.record.borrow().clone();
        match open.line.borrow().clone() {
            Some(line) if !open.has(READ_CSV) || record.is_none() => text(line),
            _ => record.unwrap_or(Mixed::Bool(false)),
        }
    })
}

unsafe extern "C" fn key(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, _| Mixed::Int(open.at.get()))
}

unsafe extern "C" fn next(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, object, name, _| {
        open.free();
        if open.has(READ_AHEAD) {
            open.read_line(object, name, true);
        }
        open.at.set(open.at.get() + 1);

        Mixed::Null
    })
}

unsafe extern "C" fn seek(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, object, name, values| {
        let line = int_of(values, 0);
        if line < 0 {
            let message = "SplFileObject::seek(): Argument #1 ($line) must be greater than or equal to 0";

            return thrown(b"valueerror", message);
        }
        if !open.rewind(object, name) {
            return Mixed::Null;
        }
        for _ in 0..line {
            if !open.read_line(object, name, true) {
                return Mixed::Null;
            }
        }
        if line > 0 && !open.has(READ_AHEAD) {
            open.at.set(open.at.get() + 1);
            open.free();
        }

        Mixed::Null
    })
}

unsafe extern "C" fn set_flags(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, values| {
        open.flags.set(int_of(values, 0));

        Mixed::Null
    })
}

unsafe extern "C" fn get_flags(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, _| Mixed::Int(open.flags.get() & FLAGS))
}

unsafe extern "C" fn set_max_line_len(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, values| {
        let longest = int_of(values, 0);
        if longest < 0 {
            let message = "SplFileObject::setMaxLineLen(): Argument #1 ($maxLength) must be greater than or equal to 0";

            return thrown(b"valueerror", message);
        }
        open.longest.set(longest);

        Mixed::Null
    })
}

unsafe extern "C" fn get_max_line_len(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, _| Mixed::Int(open.longest.get()))
}

unsafe extern "C" fn has_children(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |_, _, _, _| Mixed::Bool(false))
}

unsafe extern "C" fn get_children(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |_, _, _, _| Mixed::Null)
}

/// The dialect the values from `place` say, over the object's own. Nothing where one is refused, which is thrown.
fn dialect(own: Dialect, values: &[Mixed], place: usize, method: &str) -> Option<Dialect> {
    let refused = |at: usize, name: &str, why: &str| {
        let number = at + 1;
        thrown(b"valueerror", &format!("SplFileObject::{method}(): Argument #{number} (${name}) {why}"));
    };
    let one = |at: usize, own: u8, name: &str| match values.get(at).map(string_of) {
        None => Some(own),
        Some(given) => match given.as_slice() {
            &[byte] => Some(byte),
            _ => {
                refused(at, name, "must be a single character");

                None
            }
        },
    };
    let separator = one(place, own.separator, "separator")?;
    let enclosure = one(place + 1, own.enclosure, "enclosure")?;
    let escape = match values.get(place + 2).map(string_of) {
        None => own.escape,
        Some(given) => match given.as_slice() {
            [] => None,
            &[byte] => Some(byte),
            _ => {
                refused(place + 2, "escape", "must be empty or a single character");

                return None;
            }
        },
    };

    Some(Dialect { separator, enclosure, escape })
}

/// PHP's notice for a call that leaves out how to escape, where `setCsvControl` has not said it.
fn deprecated(open: &Open, values: &[Mixed], escape: usize, method: &str) {
    if values.len() <= escape && open.unescaped.get() {
        let message = format!(
            "SplFileObject::{method}(): the $escape parameter must be provided, as its default value will change, \
             either explicitly or via SplFileObject::setCsvControl()"
        );
        names::raise_error(handlers::E_DEPRECATED, &message);
    }
}

unsafe extern "C" fn fgetcsv(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, name, values| {
        let Some(said) = dialect(open.dialect.get(), values, 0, "fgetcsv") else {
            return Mixed::Null;
        };
        deprecated(open, values, 2, "fgetcsv");

        open.read_record(name, said, true).unwrap_or(Mixed::Bool(false))
    })
}

unsafe extern "C" fn fputcsv(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, values| {
        let Some(said) = dialect(open.dialect.get(), values, 1, "fputcsv") else {
            return Mixed::Null;
        };
        deprecated(open, values, 3, "fputcsv");
        let escape = said.escape.map_or_else(Vec::new, |escape| vec![escape]);
        let mut passed_on = vec![
            values.first().cloned().unwrap_or(Mixed::Null),
            text(vec![said.separator]),
            text(vec![said.enclosure]),
            text(escape),
        ];
        passed_on.extend(values.get(4).cloned());

        open.php(b"fputcsv", &passed_on)
    })
}

unsafe extern "C" fn set_csv_control(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, values| {
        let own = Dialect { separator: b',', enclosure: b'"', escape: Some(b'\\') };
        if let Some(said) = dialect(own, values, 0, "setCsvControl") {
            open.dialect.set(said);
            open.unescaped.set(open.unescaped.get() && values.len() <= 2);
        }

        Mixed::Null
    })
}

unsafe extern "C" fn get_csv_control(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, _| {
        let Dialect { separator, enclosure, escape } = open.dialect.get();
        let escape = escape.map_or_else(Vec::new, |escape| vec![escape]);

        Mixed::Array(Array::list([text(vec![separator]), text(vec![enclosure]), text(escape)]))
    })
}

unsafe extern "C" fn flock(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, values| open.php(b"flock", values))
}

unsafe extern "C" fn fflush(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, _| open.php(b"fflush", &[]))
}

unsafe extern "C" fn ftell(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, _| open.php(b"ftell", &[]))
}

unsafe extern "C" fn fseek(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, values| {
        open.free();

        open.php(b"fseek", values)
    })
}

unsafe extern "C" fn fgetc(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, _| {
        open.free();
        let read = open.php(b"fgetc", &[]);
        if matches!(&read, Mixed::String(byte) if &**byte == b"\n") {
            open.at.set(open.at.get() + 1);
        }

        read
    })
}

unsafe extern "C" fn fpassthru(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, _| open.php(b"fpassthru", &[]))
}

unsafe extern "C" fn fscanf(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, name, values| {
        if !open.read(name, false, false) {
            return Mixed::Null;
        }
        let line = text(open.line.borrow().clone().unwrap_or_default());

        called(b"sscanf", line, values)
    })
}

unsafe extern "C" fn fwrite(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, values| {
        if values.first().is_some_and(|data| string_of(data).is_empty()) {
            return Mixed::Int(0);
        }

        open.php(b"fwrite", values)
    })
}

unsafe extern "C" fn fread(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, values| {
        if int_of(values, 0) <= 0 {
            return thrown(b"valueerror", "SplFileObject::fread(): Argument #1 ($length) must be greater than 0");
        }

        open.php(b"fread", values)
    })
}

unsafe extern "C" fn fstat(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, _| open.php(b"fstat", &[]))
}

unsafe extern "C" fn ftruncate(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, _, _, values| {
        if int_of(values, 0) < 0 {
            let message = "SplFileObject::ftruncate(): Argument #1 ($size) must be greater than or equal to 0";

            return thrown(b"valueerror", message);
        }

        open.php(b"ftruncate", values)
    })
}

unsafe extern "C" fn to_string(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |open, object, name, _| {
        if open.line.borrow().is_none() && !open.read_line(object, name, false) {
            return Mixed::Null;
        }

        text(open.line.borrow().clone().unwrap_or_default())
    })
}
