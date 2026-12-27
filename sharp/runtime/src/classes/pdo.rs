//! ext/pdo's `PDO` and `PDOStatement`, over ext/pdo_sqlite's driver.

use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;

use crate::classes::std_class;
use crate::classes::weak_reference;
use crate::handlers;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::text_of;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::sqlite;
use crate::sqlite::Connection;
use crate::sqlite::Failure;
use crate::sqlite::Statement;
use crate::sqlite::Value;
use crate::throw;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Table;
use crate::value::Text;

const PARAM_NULL: i64 = 0;
const PARAM_BOOL: i64 = 5;
const PARAM_INT: i64 = 1;
const PARAM_STR: i64 = 2;
const PARAM_LOB: i64 = 3;

const ATTR_STATEMENT_CLASS: i64 = 13;
const FETCH_DEFAULT: i64 = 0;
const FETCH_LAZY: i64 = 1;
const FETCH_ASSOC: i64 = 2;
const FETCH_NUM: i64 = 3;
const FETCH_BOTH: i64 = 4;
const FETCH_OBJ: i64 = 5;
const FETCH_COLUMN: i64 = 7;
const FETCH_CLASS: i64 = 8;
const FETCH_INTO: i64 = 9;
const FETCH_FUNC: i64 = 10;
const FETCH_NAMED: i64 = 11;
const FETCH_KEY_PAIR: i64 = 12;
const FETCH_GROUP: i64 = 32;
const FETCH_UNIQUE: i64 = 64;
const FETCH_CLASSTYPE: i64 = 128;
const FETCH_PROPS_LATE: i64 = 256;
/// The bits of a fetch mode that say how a row is read, and those that say how rows are gathered.
const FLAGS: i64 = FETCH_GROUP | FETCH_UNIQUE | FETCH_CLASSTYPE | FETCH_PROPS_LATE | 512;

const ATTR_TIMEOUT: i64 = 2;
const ATTR_ERRMODE: i64 = 3;
const ATTR_SERVER_VERSION: i64 = 4;
const ATTR_CLIENT_VERSION: i64 = 5;
const ATTR_CASE: i64 = 8;
const ATTR_ORACLE_NULLS: i64 = 11;
const ATTR_PERSISTENT: i64 = 12;
const ATTR_DRIVER_NAME: i64 = 16;
const ATTR_STRINGIFY_FETCHES: i64 = 17;
const ATTR_DEFAULT_FETCH_MODE: i64 = 19;
const ATTR_OPEN_FLAGS: i64 = 1000;

const ERRMODE_SILENT: i64 = 0;
const ERRMODE_WARNING: i64 = 1;
const ERRMODE_EXCEPTION: i64 = 2;
const CASE_UPPER: i64 = 1;
const CASE_LOWER: i64 = 2;
const NULL_EMPTY_STRING: i64 = 1;
const NULL_TO_STRING: i64 = 2;

/// How a connection answers, which its statements answer by too.
#[derive(Clone, Copy)]
struct Settings {
    errors: i64,
    fetch: i64,
    case: i64,
    nulls: i64,
    stringify: bool,
}

/// What the last call of a connection or a statement failed with: the SQLSTATE, and SQLite's code and message.
#[derive(Clone, Default)]
struct Said {
    state: Vec<u8>,
    driver: Option<Failure>,
}

impl Said {
    fn info(&self) -> Mixed {
        let state = if self.state.is_empty() { Mixed::Null } else { Mixed::text(&self.state) };
        let code = self.driver.as_ref().map_or(Mixed::Null, |failure| Mixed::Int(failure.code));
        let message = self.driver.as_ref().map_or(Mixed::Null, |failure| Mixed::text(&failure.message));

        Mixed::Array(Array::list([state, code, message]))
    }

    fn state(&self) -> Mixed {
        if self.state.is_empty() { Mixed::Null } else { Mixed::text(&self.state) }
    }
}

struct Database {
    connection: Rc<Connection>,
    settings: Cell<Settings>,
    said: RefCell<Said>,
    /// The class `ATTR_STATEMENT_CLASS` names, with what its constructor takes, or none for `PDOStatement`.
    statement_class: RefCell<Option<(Vec<u8>, Option<Array>)>>,
}

/// What a fetch mode reads beside the row.
#[derive(Clone, Default)]
struct Into {
    mode: i64,
    column: usize,
    class: Vec<u8>,
    arguments: Vec<Mixed>,
    object: Option<Mixed>,
}

struct Query {
    statement: Statement,
    database: Rc<Database>,
    text: Vec<u8>,
    said: RefCell<Said>,
    into: RefCell<Into>,
    /// Whether a row waits that `execute` stepped to, and whether the rows are over.
    waiting: Cell<bool>,
    over: Cell<bool>,
    changed: Cell<i64>,
    /// The values `bindValue` gave, by place, each with its type.
    bound: RefCell<Vec<(i64, Mixed, i64)>>,
    /// The row a `foreach` is on, and its number.
    current: RefCell<(Mixed, i64)>,
    /// A `WeakReference` to the `PDORow` of the statement's rows, or null before there is one.
    row: RefCell<Mixed>,
}

static DATABASE: Table = Table::built_in::<Rc<Database>>();
static STATEMENT: Table = Table::built_in::<Box<Query>>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: b"PDO",
    table: &DATABASE,
    make: construct,
    methods: &[
        (b"beginTransaction", begin),
        (b"commit", commit),
        (b"errorCode", error_code),
        (b"errorInfo", error_info),
        (b"exec", exec),
        (b"getAttribute", get_attribute),
        (b"inTransaction", in_transaction),
        (b"lastInsertId", last_insert_id),
        (b"prepare", prepare),
        (b"query", query),
        (b"quote", quote),
        (b"rollBack", roll_back),
        (b"setAttribute", set_attribute),
    ],
    statics: &[(b"getAvailableDrivers", drivers)],
};

pub(crate) static STATEMENT_CLASS: BuiltIn = BuiltIn {
    name: b"PDOStatement",
    table: &STATEMENT,
    make: unmade,
    methods: &[
        (b"bindValue", bind_value),
        (b"closeCursor", close_cursor),
        (b"columnCount", column_count),
        (b"errorCode", statement_error_code),
        (b"errorInfo", statement_error_info),
        (b"execute", execute),
        (b"fetch", fetch),
        (b"fetchAll", fetch_all),
        (b"fetchColumn", fetch_column),
        (b"fetchObject", fetch_object),
        (b"getColumnMeta", column_meta),
        (b"getIterator", iterator),
        (b"rowCount", row_count),
        (b"setFetchMode", set_fetch_mode),
    ],
    statics: &[],
};

/// What the iterator holds: its statement.
struct Walked(Reference);

static ITERATOR: Table = Table::built_in::<Walked>();

/// What `foreach` over a statement walks, which holds the statement.
pub(crate) static ITERATOR_CLASS: BuiltIn = BuiltIn {
    name: b"InternalIterator",
    table: &ITERATOR,
    make: unmade,
    methods: &[(b"rewind", rewind), (b"valid", valid), (b"current", current), (b"key", key), (b"next", next)],
    statics: &[],
};

/// What a `PDORow` holds: its statement, whose current row it reads.
struct Row(Reference);

static ROW: Table = Table::built_in::<Row>();

pub(crate) static ROW_CLASS: BuiltIn =
    BuiltIn { name: b"PDORow", table: &ROW, make: made_by_hand, methods: &[], statics: &[] };

unsafe extern "C" fn made_by_hand(_: *const c_void, _: *const Words, _: usize) -> Words {
    exception("You may not create a PDORow manually", Mixed::Int(0), Mixed::Null);

    Words::default()
}

/// The statement a `PDORow` reads, none for any other object.
fn read_by(object: &Reference) -> Option<&Query> {
    let row = object.held_by::<Row>(&ROW)?;

    row.0.held_by::<Box<Query>>(&STATEMENT).map(|query| &**query)
}

/// The `PDORow` of the statement, which is one object as long as something holds it.
fn lazy(query: &Query, statement: &Mixed) -> Mixed {
    let held = weak_reference::target(&query.row.borrow());
    let row = held.or_else(|| {
        let Mixed::Object(statement) = statement else {
            return None;
        };
        let row = Reference::built_in(&ROW, Row(statement.clone()));
        *query.row.borrow_mut() = weak_reference::to(&row);

        Some(row)
    });

    row.map_or(Mixed::Null, Mixed::Object)
}

/// The current row's column of the place, null once the rows are over.
fn current_value(query: &Query, column: usize) -> Mixed {
    if query.over.get() { Mixed::Null } else { value_of(query, column) }
}

/// The current row's column of the name or the place, null where there is none.
fn column(query: &Query, key: &Mixed) -> Mixed {
    let columns = 0..query.statement.columns();
    let at = match key {
        Mixed::Int(at) => usize::try_from(*at).ok().filter(|at| columns.contains(at)),
        other => {
            let name = text_of(other, &mut names::warn);
            if name == b"queryString" {
                return Mixed::text(&query.text);
            }

            let named = columns.clone().find(|&at| name_of(query, at) == name);
            named.or_else(|| {
                let at = std::str::from_utf8(&name).ok()?.parse().ok()?;

                columns.contains(&at).then_some(at)
            })
        }
    };

    at.map_or(Mixed::Null, |at| current_value(query, at))
}

/// `$statement->queryString`, and every property of a `PDORow`. None for any other object or name.
pub(crate) fn property(object: &Reference, name: &[u8]) -> Option<Mixed> {
    if let Some(query) = read_by(object) {
        return Some(column(query, &Mixed::text(name)));
    }
    let query = object.held_by::<Box<Query>>(&STATEMENT)?;

    (name == b"queryString").then(|| Mixed::text(&query.text))
}

/// What `$row[$key]` and `isset` of it answer, by the `ArrayAccess` method they ask for. None for any other object.
pub(crate) fn offset(object: &Mixed, method: &[u8], values: &[&Mixed]) -> Option<Mixed> {
    let Mixed::Object(object) = object else {
        return None;
    };
    let query = read_by(object)?;
    let key = values.first().copied().unwrap_or(&Mixed::Null);
    let refused = |why: &str| {
        assert!(names::raise(b"error", why), "{why}");
        Mixed::Null
    };

    Some(match method {
        b"offsetGet" => column(query, key),
        b"offsetExists" => Mixed::Bool(!matches!(column(query, key), Mixed::Null)),
        b"offsetSet" => refused("Cannot write to PDORow offset"),
        _ => refused("Cannot unset PDORow offset"),
    })
}

/// Throws PHP's `Error` for a write to a `PDORow`, and gives whether the object is one.
pub(crate) fn refuses(object: &Reference, why: &str) -> bool {
    let row = read_by(object).is_some();
    if row {
        assert!(names::raise(b"error", why), "{why}");
    }

    row
}

/// What `var_dump` and `print_r` show a `PDORow` to have. None for any other object.
pub(super) fn shown(object: &Reference) -> Option<Vec<names::Property>> {
    let query = read_by(object)?;
    let property = |name: Vec<u8>, value| {
        let (declared_by, visibility) = (b"PDORow".to_vec(), names::Visibility::Public);

        names::Property { name, visibility, declared_by, value, unwritten: None }
    };
    let columns = (0..query.statement.columns()).map(|at| property(name_of(query, at), current_value(query, at)));
    let text = property(b"queryString".to_vec(), Mixed::text(&query.text));

    Some(std::iter::once(text).chain(columns).collect())
}

/// PHP's name of a SQLSTATE that SQLite's codes give.
fn state_of(code: i64) -> (&'static str, &'static str) {
    match code & 0xff {
        9 => ("01002", "Disconnect error"),
        12 => ("42S02", "Base table or view not found"),
        18 => ("22001", "String data, right truncated"),
        19 => ("23000", "Integrity constraint violation"),
        22 => ("HYC00", "Optional feature not implemented"),
        _ => ("HY000", "General error"),
    }
}

fn exception(message: &str, code: Mixed, info: Mixed) {
    let passed = vec![Mixed::text(message.as_bytes()), code, Mixed::Null, info];
    let made = names::invoke_new(b"PDOException", passed);
    if throw::throwing() || !matches!(made, Mixed::Object(_)) {
        assert!(names::raise(b"error", message) || throw::throwing(), "{message}");
        return;
    }
    names::rethrow(made);
}

/// Keeps what failed, and says it as the connection's error mode does. Gives `false`, which the call then answers.
fn failed(settings: Settings, said: &RefCell<Said>, function: &str, failure: Failure) -> Mixed {
    let (state, description) = state_of(failure.code);
    let text = String::from_utf8_lossy(&failure.message);
    let message = format!("SQLSTATE[{state}]: {description}: {} {text}", failure.code);
    let kept = Said { state: state.as_bytes().to_vec(), driver: Some(failure) };
    let info = kept.info();
    *said.borrow_mut() = kept;
    report(settings.errors, function, &message, state, info);

    Mixed::Bool(false)
}

fn report(errors: i64, function: &str, message: &str, state: &str, info: Mixed) {
    match errors {
        ERRMODE_SILENT => {}
        ERRMODE_WARNING => names::warn(&format!("{function}(): {message}")),
        _ => exception(message, Mixed::text(state.as_bytes()), info),
    }
}

/// The values a method's call passes, its object first.
///
/// # Safety
///
/// `arguments` points at `count` values, and the call gives one holder of each.
unsafe fn passed(arguments: *const Words, count: usize) -> Vec<Mixed> {
    // SAFETY: the caller's contract above.
    let words = unsafe { std::slice::from_raw_parts(arguments, count) };
    // SAFETY: a call gives one holder of each argument.
    words.iter().map(|words| unsafe { words.take() }).collect()
}

/// What a method does with what its object holds and the other values its call passes.
///
/// # Safety
///
/// As `passed`, the first value an object of the table.
unsafe fn method<T>(
    table: &'static Table,
    arguments: *const Words,
    count: usize,
    answer: impl FnOnce(&T, &Mixed, &[Mixed]) -> Mixed,
) -> Words
where
    T: 'static,
{
    // SAFETY: the caller's contract above.
    let values = unsafe { passed(arguments, count) };
    let Some((object @ Mixed::Object(held), rest)) = values.split_first() else {
        panic!("a method of PDO runs on its object");
    };
    let Some(inner) = held.held_by::<T>(table) else {
        panic!("a method of PDO runs on its object");
    };

    Words::new(answer(inner, object, rest))
}

macro_rules! on_database {
    ($name:ident, $answer:expr) => {
        unsafe extern "C" fn $name(_: *const c_void, arguments: *const Words, count: usize) -> Words {
            // SAFETY: a method's call passes its arguments so.
            unsafe { method::<Rc<Database>>(&DATABASE, arguments, count, $answer) }
        }
    };
}

macro_rules! on_statement {
    ($name:ident, $answer:expr) => {
        unsafe extern "C" fn $name(_: *const c_void, arguments: *const Words, count: usize) -> Words {
            let answer: fn(&Query, &Mixed, &[Mixed]) -> Mixed = $answer;
            // SAFETY: a method's call passes its arguments so.
            unsafe {
                method::<Box<Query>>(&STATEMENT, arguments, count, |query, object, rest| answer(query, object, rest))
            }
        }
    };
}

fn string(value: Option<&Mixed>) -> Vec<u8> {
    value.map_or_else(Vec::new, |value| text_of(value, &mut names::warn))
}

fn int(value: Option<&Mixed>, otherwise: i64) -> i64 {
    match value {
        None => otherwise,
        Some(value) => crate::compiled::int(value),
    }
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call gives one holder of each argument.
    let values = unsafe { passed(arguments, count) };

    Words::new(opened(&values))
}

fn opened(values: &[Mixed]) -> Mixed {
    let dsn = string(values.first());
    let Some(path) = dsn.strip_prefix(b"sqlite:") else {
        exception("could not find driver", Mixed::Int(0), Mixed::Null);
        return Mixed::Null;
    };
    let options = match values.get(3) {
        Some(Mixed::Array(options)) => options.clone(),
        _ => Array::new(),
    };
    let flags = options.get(&Key::Word(ATTR_OPEN_FLAGS));
    let flags = flags.map_or(sqlite::READ_WRITE_CREATE, |flags| crate::compiled::int(&flags) as i32);
    let connection = match Connection::open(if path.is_empty() { b":memory:" } else { path }, flags) {
        Some(Ok(connection)) => connection,
        Some(Err(failure)) => {
            let text = String::from_utf8_lossy(&failure.message);
            let message = format!("SQLSTATE[HY000] [{}] {text}", failure.code);
            let info = Said { state: b"HY000".to_vec(), driver: Some(failure.clone()) }.info();
            exception(&message, Mixed::Int(failure.code), info);
            return Mixed::Null;
        }
        None => {
            exception("could not find driver", Mixed::Int(0), Mixed::Null);
            return Mixed::Null;
        }
    };
    connection.busy_timeout(60_000);
    let settings = Settings { errors: ERRMODE_EXCEPTION, fetch: FETCH_BOTH, case: 0, nulls: 0, stringify: false };
    let said = RefCell::default();
    let statement_class = RefCell::default();
    let database = Rc::new(Database { connection, settings: Cell::new(settings), said, statement_class });
    for (key, value) in options.iter() {
        if let Key::Word(attribute) = key {
            set(&database, attribute, &value);
        }
    }

    Mixed::Object(Reference::built_in(&DATABASE, database))
}

/// The class a value of `ATTR_STATEMENT_CLASS` names, or PHP's error for a value that names none.
fn statement_class(value: &Mixed) -> Option<Option<(Vec<u8>, Option<Array>)>> {
    let refused = |why: &str| {
        let why = format!("PDO::setAttribute(): {why}");
        assert!(names::raise(b"typeerror", &why), "{why}");
        None
    };
    let Mixed::Array(held) = value else {
        return refused("Argument #2 ($value) PDO::ATTR_STATEMENT_CLASS value must be of type array");
    };
    let Some(Mixed::String(class)) = held.get(&Key::Word(0)) else {
        return refused("Argument #2 ($value) PDO::ATTR_STATEMENT_CLASS class must be a valid class");
    };
    let arguments = match held.get(&Key::Word(1)) {
        None => None,
        Some(Mixed::Array(arguments)) => Some(arguments),
        Some(_) => return refused("Argument #2 ($value) PDO::ATTR_STATEMENT_CLASS constructor_args must be of type ?array"),
    };
    if class.eq_ignore_ascii_case(b"PDOStatement") {
        return Some(None);
    }
    if !names::knows(&class) {
        return refused("Argument #2 ($value) PDO::ATTR_STATEMENT_CLASS class must be a valid class");
    }
    if !names::extends(&class, b"SharpPDOStatement", false) {
        return refused("Argument #2 ($value) PDO::ATTR_STATEMENT_CLASS class must be derived from PDOStatement");
    }

    Some(Some((class.to_vec(), arguments)))
}

/// The statement as the class `ATTR_STATEMENT_CLASS` names, which holds it, or itself where it names none.
fn classed(database: &Database, query: Query) -> Mixed {
    let text = query.text.clone();
    let statement = object(query);
    let Some((class, arguments)) = database.statement_class.borrow().clone() else {
        return statement;
    };
    let Some(made) = names::bare(&class) else {
        return statement;
    };
    if let Mixed::Object(held) = &made {
        // The properties are those of the class written for `PDOStatement`, which the program's class extends.
        for (name, value) in [(b"sharpHeld".as_slice(), statement), (b"queryString", Mixed::text(&text))] {
            if let Some(value) = names::write_field(held, name, value, b"SharpPDOStatement") {
                std_class::set_property(&made, &Text::new(name.to_vec()), value);
            }
        }
    }
    if names::has_method(&class, b"__construct") {
        let arguments = arguments.map(|held| held.iter().map(|(_, value)| value).collect::<Vec<_>>());
        let passed = std::iter::once(made.clone()).chain(arguments.unwrap_or_default()).collect();
        drop(names::invoke_method(b"__construct", passed, &class));
    }

    made
}

fn set(database: &Database, attribute: i64, value: &Mixed) -> bool {
    let mut settings = database.settings.get();
    let number = crate::compiled::int(value);
    match attribute {
        ATTR_ERRMODE => {
            if !(ERRMODE_SILENT..=ERRMODE_EXCEPTION).contains(&number) {
                let why = "PDO::setAttribute(): Argument #2 ($value) Error mode must be one of the PDO::ERRMODE_* \
                           constants";
                assert!(names::raise(b"valueerror", why), "{why}");
                return false;
            }
            settings.errors = number;
        }
        ATTR_DEFAULT_FETCH_MODE => settings.fetch = number,
        ATTR_CASE => settings.case = number,
        ATTR_ORACLE_NULLS => settings.nulls = number,
        ATTR_STRINGIFY_FETCHES => settings.stringify = value.to_bool(),
        ATTR_TIMEOUT => database.connection.busy_timeout(number.saturating_mul(1000)),
        ATTR_OPEN_FLAGS => {}
        ATTR_STATEMENT_CLASS => match statement_class(value) {
            Some(class) => *database.statement_class.borrow_mut() = class,
            None => return false,
        },
        _ => return false,
    }
    database.settings.set(settings);

    true
}

on_database!(set_attribute, |database: &Rc<Database>, _, rest| {
    Mixed::Bool(set(database, int(rest.first(), 0), rest.get(1).unwrap_or(&Mixed::Null)))
});

on_database!(get_attribute, |database: &Rc<Database>, _, rest| {
    let settings = database.settings.get();
    match int(rest.first(), 0) {
        ATTR_ERRMODE => Mixed::Int(settings.errors),
        ATTR_DEFAULT_FETCH_MODE => Mixed::Int(settings.fetch),
        ATTR_CASE => Mixed::Int(settings.case),
        ATTR_ORACLE_NULLS => Mixed::Int(settings.nulls),
        ATTR_STRINGIFY_FETCHES => Mixed::Bool(settings.stringify),
        ATTR_STATEMENT_CLASS => {
            let held = database.statement_class.borrow().clone();
            let (class, arguments) = held.unwrap_or_else(|| (b"PDOStatement".to_vec(), None));
            let class = std::iter::once(Mixed::text(&class));

            Mixed::Array(Array::list(class.chain(arguments.map(Mixed::Array))))
        }
        ATTR_PERSISTENT => Mixed::Bool(false),
        ATTR_DRIVER_NAME => Mixed::text(b"sqlite"),
        ATTR_SERVER_VERSION | ATTR_CLIENT_VERSION => Mixed::text(&sqlite::version().unwrap_or_default()),
        _ => {
            let why = "Driver does not support that attribute";
            let message = format!("SQLSTATE[IM001]: Driver does not support this function: {why}");
            let kept = Said { state: b"IM001".to_vec(), driver: None };
            let info = kept.info();
            *database.said.borrow_mut() = kept;
            report(settings.errors, "PDO::getAttribute", &message, "IM001", info);

            Mixed::Bool(false)
        }
    }
});

unsafe extern "C" fn drivers(_: *const c_void, _: *const Words, _: usize) -> Words {
    let held = sqlite::version().map(|_| Mixed::text(b"sqlite"));

    Words::new(Mixed::Array(Array::list(held)))
}

/// Runs the SQL, and gives the rows it changed.
fn run(database: &Database, sql: &[u8], function: &str) -> Mixed {
    *database.said.borrow_mut() = Said { state: b"00000".to_vec(), driver: None };
    match database.connection.execute(sql) {
        Ok(()) => Mixed::Int(database.connection.changes()),
        Err(failure) => failed(database.settings.get(), &database.said, function, failure),
    }
}

on_database!(exec, |database: &Rc<Database>, _, rest| {
    let sql = string(rest.first());
    if sql.is_empty() {
        let why = "PDO::exec(): Argument #1 ($statement) must not be empty";
        assert!(names::raise(b"valueerror", why), "{why}");
        return Mixed::Bool(false);
    }

    run(database, &sql, "PDO::exec")
});

/// Whether a transaction opens or ends as asked, or PDO's error where one is or isn't open already.
fn transaction(database: &Database, open: bool, sql: &[u8], function: &str) -> Mixed {
    if database.connection.in_transaction() != open {
        let why = if open { "There is no active transaction" } else { "There is already an active transaction" };
        exception(why, Mixed::Int(0), Mixed::Null);
        return Mixed::Bool(false);
    }

    Mixed::Bool(!matches!(run(database, sql, function), Mixed::Bool(false)))
}

on_database!(begin, |database: &Rc<Database>, _, _| transaction(database, false, b"BEGIN", "PDO::beginTransaction"));
on_database!(commit, |database: &Rc<Database>, _, _| transaction(database, true, b"COMMIT", "PDO::commit"));
on_database!(roll_back, |database: &Rc<Database>, _, _| transaction(database, true, b"ROLLBACK", "PDO::rollBack"));
on_database!(in_transaction, |database: &Rc<Database>, _, _| { Mixed::Bool(database.connection.in_transaction()) });
on_database!(last_insert_id, |database: &Rc<Database>, _, _| {
    Mixed::text(database.connection.last_insert_rowid().to_string().as_bytes())
});
on_database!(error_code, |database: &Rc<Database>, _, _| database.said.borrow().state());
on_database!(error_info, |database: &Rc<Database>, _, _| {
    let said = database.said.borrow();
    if said.state.is_empty() {
        Mixed::Array(Array::list([Mixed::text(b""), Mixed::Null, Mixed::Null]))
    } else {
        said.info()
    }
});
on_database!(quote, |_: &Rc<Database>, _, rest| {
    let text = string(rest.first());
    let mut quoted = vec![b'\''];
    for byte in text {
        quoted.push(byte);
        if byte == b'\'' {
            quoted.push(byte);
        }
    }
    quoted.push(b'\'');

    Mixed::String(Text::new(quoted))
});

fn prepared(database: &Rc<Database>, sql: Vec<u8>, function: &str) -> Option<Query> {
    if sql.is_empty() {
        let why = format!("{function}(): Argument #1 ($query) must not be empty");
        assert!(names::raise(b"valueerror", &why), "{why}");
        return None;
    }
    *database.said.borrow_mut() = Said { state: b"00000".to_vec(), driver: None };
    let statement = match database.connection.prepare(&sql) {
        Ok((Some(statement), _)) => statement,
        Ok((None, _)) => return None,
        Err(failure) => {
            failed(database.settings.get(), &database.said, function, failure);
            return None;
        }
    };
    let into = Into { mode: database.settings.get().fetch, ..Into::default() };

    Some(Query {
        statement,
        database: Rc::clone(database),
        text: sql,
        said: RefCell::default(),
        into: RefCell::new(into),
        waiting: Cell::new(false),
        over: Cell::new(true),
        changed: Cell::new(0),
        bound: RefCell::default(),
        current: RefCell::new((Mixed::Bool(false), 0)),
        row: RefCell::new(Mixed::Null),
    })
}

fn object(query: Query) -> Mixed {
    Mixed::Object(Reference::built_in(&STATEMENT, Box::new(query)))
}

on_database!(prepare, |database: &Rc<Database>, _, rest| {
    let kept = database.statement_class.borrow().clone();
    let options = match rest.get(1) {
        Some(Mixed::Array(options)) => options.get(&Key::Word(ATTR_STATEMENT_CLASS)),
        _ => None,
    };
    if let Some(value) = options {
        let Some(class) = statement_class(&value) else {
            return Mixed::Bool(false);
        };
        *database.statement_class.borrow_mut() = class;
    }
    let query = prepared(database, string(rest.first()), "PDO::prepare");
    let statement = query.map_or(Mixed::Bool(false), |query| classed(database, query));
    *database.statement_class.borrow_mut() = kept;

    statement
});

on_database!(query, |database: &Rc<Database>, _, rest| {
    let Some(query) = prepared(database, string(rest.first()), "PDO::query") else {
        return Mixed::Bool(false);
    };
    if rest.len() > 1 && !matches!(rest[1], Mixed::Null) && !fetch_as(&query, &rest[1..], "PDO::query", 2) {
        return Mixed::Bool(false);
    }
    if !executed(&query, "PDO::query") {
        return Mixed::Bool(false);
    }

    classed(database, query)
});

unsafe extern "C" fn unmade(_: *const c_void, _: *const Words, _: usize) -> Words {
    Words::new(Mixed::Object(Reference::dynamic()))
}

/// Binds the value to the placeholder as its type says.
fn bind(query: &Query, place: i64, value: &Mixed, kind: i64) -> Result<(), Failure> {
    let held;
    let value = match (kind, value) {
        (PARAM_NULL, _) | (_, Mixed::Null) => Value::Null,
        (PARAM_INT | PARAM_BOOL, _) => Value::Int(crate::compiled::int(value)),
        _ => {
            held = text_of(value, &mut names::warn);
            if kind == PARAM_LOB { Value::Blob(&held) } else { Value::Text(&held) }
        }
    };

    query.statement.bind(place, &value)
}

/// The place of a placeholder a call names, from 1, or none where the statement has none such.
fn place(query: &Query, name: &Key) -> Option<i64> {
    let found = match name {
        Key::Word(index) => *index + 1,
        Key::Text(name) if name.first() == Some(&b':') => query.statement.parameter(name),
        Key::Text(name) => query.statement.parameter(&[b":".as_slice(), name].concat()),
    };

    (found > 0 && usize::try_from(found).is_ok_and(|found| found <= query.statement.parameters())).then_some(found)
}

/// Runs the statement from its start, and steps to its first row.
fn executed(query: &Query, function: &str) -> bool {
    *query.said.borrow_mut() = Said { state: b"00000".to_vec(), driver: None };
    let stepped = query.statement.step();
    let columns = query.statement.columns();
    match stepped {
        Ok(row) => {
            query.waiting.set(row);
            query.over.set(!row);
            query.changed.set(if columns == 0 { query.statement.connection().changes() } else { 0 });
            if !row {
                query.statement.reset();
            }

            true
        }
        Err(failure) => {
            query.statement.reset();
            query.over.set(true);
            failed(query.database.settings.get(), &query.said, function, failure);

            false
        }
    }
}

on_statement!(execute, |query: &Query, _, rest| {
    query.statement.reset();
    let settings = query.database.settings.get();
    let bound: Result<(), Failure> = match rest.first() {
        Some(Mixed::Array(values)) => {
            query.statement.clear_bindings();
            values.iter().try_for_each(|(name, value)| match place(query, &name) {
                Some(place) => bind(query, place, &value, PARAM_STR),
                None => Err(Failure { code: 25, message: b"column index out of range".to_vec() }),
            })
        }
        _ => query.bound.borrow().iter().try_for_each(|(place, value, kind)| bind(query, *place, value, *kind)),
    };
    if let Err(failure) = bound {
        failed(settings, &query.said, "PDOStatement::execute", failure);
        return Mixed::Bool(false);
    }

    Mixed::Bool(executed(query, "PDOStatement::execute"))
});

on_statement!(bind_value, |query: &Query, _, rest| {
    let name = match rest.first() {
        Some(Mixed::Int(index)) if *index < 1 => {
            let why = "PDOStatement::bindValue(): Argument #1 ($param) must be greater than or equal to 1";
            assert!(names::raise(b"valueerror", why), "{why}");
            return Mixed::Bool(false);
        }
        Some(Mixed::Int(index)) => Key::Word(*index - 1),
        other => Key::Text(Text::new(string(other))),
    };
    let Some(place) = place(query, &name) else {
        let failure = Failure { code: 25, message: b"column index out of range".to_vec() };
        failed(query.database.settings.get(), &query.said, "PDOStatement::bindValue", failure);
        return Mixed::Bool(false);
    };
    let value = rest.get(1).cloned().unwrap_or(Mixed::Null);
    let mut bound = query.bound.borrow_mut();
    bound.retain(|held| held.0 != place);
    bound.push((place, value, int(rest.get(2), PARAM_STR)));

    Mixed::Bool(true)
});

on_statement!(close_cursor, |query: &Query, _, _| {
    query.statement.reset();
    query.waiting.set(false);
    query.over.set(true);

    Mixed::Bool(true)
});

on_statement!(column_count, |query: &Query, _, _| Mixed::Int(query.statement.columns() as i64));
on_statement!(row_count, |query: &Query, _, _| Mixed::Int(query.changed.get()));
on_statement!(statement_error_code, |query: &Query, _, _| query.said.borrow().state());
on_statement!(statement_error_info, |query: &Query, _, _| {
    let said = query.said.borrow();
    if said.state.is_empty() {
        Mixed::Array(Array::list([Mixed::text(b""), Mixed::Null, Mixed::Null]))
    } else {
        said.info()
    }
});

/// Whether a row is there to read: the one `execute` stepped to, or the next.
fn stepped(query: &Query, function: &str) -> bool {
    if query.waiting.replace(false) {
        return true;
    }
    if query.over.get() {
        return false;
    }
    match query.statement.step() {
        Ok(true) => true,
        Ok(false) => {
            query.over.set(true);
            query.statement.reset();

            false
        }
        Err(failure) => {
            query.over.set(true);
            query.statement.reset();
            failed(query.database.settings.get(), &query.said, function, failure);

            false
        }
    }
}

/// The value of the row's column, as the connection's settings give it.
fn value_of(query: &Query, column: usize) -> Mixed {
    let settings = query.database.settings.get();
    let value = match query.statement.value(column) {
        Value::Null => Mixed::Null,
        Value::Int(value) => Mixed::Int(value),
        Value::Float(value) => Mixed::Float(value),
        Value::Text(text) | Value::Blob(text) => Mixed::text(text),
    };
    match value {
        Mixed::Null if settings.nulls == NULL_TO_STRING => Mixed::text(b""),
        Mixed::String(text) if settings.nulls == NULL_EMPTY_STRING && text.is_empty() => Mixed::Null,
        value @ (Mixed::Int(_) | Mixed::Float(_)) if settings.stringify => {
            Mixed::text(&text_of(&value, &mut names::warn))
        }
        value => value,
    }
}

fn name_of(query: &Query, column: usize) -> Vec<u8> {
    let name = query.statement.name(column);
    match query.database.settings.get().case {
        CASE_UPPER => name.to_ascii_uppercase(),
        CASE_LOWER => name.to_ascii_lowercase(),
        _ => name,
    }
}

fn key_of(name: Vec<u8>) -> Key {
    crate::mixed::key_of(&Text::new(name))
}

/// The row's columns from `first` on, as the mode gives them.
fn entries(query: &Query, mode: i64, first: usize) -> Array {
    let mut row = Array::new();
    let mut seen: Vec<Key> = Vec::new();
    let mut next = 0;
    for column in first..query.statement.columns() {
        let value = value_of(query, column);
        if mode == FETCH_NUM {
            row.push(value);
            continue;
        }
        let name = key_of(name_of(query, column));
        match mode {
            FETCH_BOTH => {
                row.insert(name, value.clone());
                row.insert(Key::Word(next), value);
                next += 1;
            }
            FETCH_NAMED if seen.contains(&name) => {
                let mut held = match row.get(&name) {
                    Some(Mixed::Array(held)) if seen.iter().filter(|&one| *one == name).count() > 1 => held,
                    held => Array::list(held),
                };
                held.push(value);
                row.insert(name.clone(), Mixed::Array(held));
                seen.push(name);
            }
            _ => {
                seen.push(name.clone());
                row.insert(name, value);
            }
        }
    }

    row
}

fn assign(object: &Mixed, query: &Query, first: usize) {
    for column in first..query.statement.columns() {
        let value = value_of(query, column);
        std_class::fill_property(object, &name_of(query, column), value);
    }
}

/// A new object of the class with the row's columns as its properties, which its constructor runs after, or before
/// with `FETCH_PROPS_LATE`.
fn instance(query: &Query, class: &[u8], arguments: &[Mixed], late: bool, first: usize) -> Option<Mixed> {
    if class.is_empty() || class.eq_ignore_ascii_case(b"stdClass") {
        let object = std_class::new();
        assign(&object, query, first);
        return Some(object);
    }
    handlers::load_class(class);
    if !names::knows(class) {
        let why = format!("Class \"{}\" does not exist", String::from_utf8_lossy(class));
        assert!(names::raise(b"error", &why), "{why}");
        return None;
    }
    let bare = !late && names::has_method(class, names::BARE);
    let object = if bare {
        names::invoke_static(class, names::BARE, Vec::new(), class)
    } else {
        names::invoke_new(class, arguments.to_vec())
    };
    if throw::throwing() {
        return None;
    }
    assign(&object, query, first);
    if bare && names::has_method(class, b"__construct") {
        // As a call by name, which gives each parameter left out its default.
        let method = [object.clone(), Mixed::text(b"__construct")];
        let _ = names::call_value(&Mixed::Array(Array::list(method)), arguments.to_vec());
    }

    (!throw::throwing()).then_some(object)
}

/// The next row as the mode reads it, from the column `first` on, or none once there is no row.
fn row(query: &Query, into: &Into, first: usize, function: &str) -> Option<Mixed> {
    let mode = match into.mode & !FLAGS {
        FETCH_DEFAULT => query.database.settings.get().fetch & !FLAGS,
        mode => mode,
    };
    if !stepped(query, function) {
        return None;
    }
    match mode {
        FETCH_ASSOC | FETCH_NUM | FETCH_BOTH | FETCH_NAMED => Some(Mixed::Array(entries(query, mode, first))),
        FETCH_OBJ => instance(query, b"", &[], false, first),
        FETCH_COLUMN => {
            let column = if first > 0 { first } else { into.column };
            if column >= query.statement.columns() {
                assert!(names::raise(b"valueerror", "Invalid column index"), "a column is out of range");
                return None;
            }
            Some(value_of(query, column))
        }
        FETCH_CLASS => {
            let late = into.mode & FETCH_PROPS_LATE != 0;
            if into.mode & FETCH_CLASSTYPE != 0 {
                let class = text_of(&value_of(query, first), &mut names::warn);
                let class = if names::knows(&class) { class } else { b"stdClass".to_vec() };
                return instance(query, &class, &into.arguments, late, first + 1);
            }
            instance(query, &into.class, &into.arguments, late, first)
        }
        FETCH_INTO => {
            let object = into.object.clone()?;
            assign(&object, query, first);
            Some(object)
        }
        FETCH_KEY_PAIR => {
            if query.statement.columns() != 2 {
                let why = "SQLSTATE[HY000]: General error: PDO::FETCH_KEY_PAIR fetch mode requires the result set to \
                           contain exactly 2 columns.";
                exception(why, Mixed::text(b"HY000"), Mixed::Null);
                return None;
            }
            let mut pair = Array::new();
            pair.insert(key_of(text_of(&value_of(query, 0), &mut names::warn)), value_of(query, 1));
            Some(Mixed::Array(pair))
        }
        _ => {
            let why =
                "PDO::FETCH_BOUND, PDO::FETCH_FUNC in fetch() and a foreach of PDO::FETCH_LAZY are not answered yet";
            assert!(names::raise(b"error", why), "{why}");
            None
        }
    }
}

/// Takes the mode and its arguments as `setFetchMode` does, or says PHP's error.
fn fetch_as(query: &Query, arguments: &[Mixed], function: &str, place: usize) -> bool {
    let mode = int(arguments.first(), FETCH_DEFAULT);
    let mut into = Into { mode, ..Into::default() };
    let refused = |class: &[u8], why: String| {
        assert!(names::raise(class, &why), "{why}");
        false
    };
    let rest = arguments.get(1..).unwrap_or_default();
    match mode & !FLAGS {
        FETCH_COLUMN => {
            let Some(column) = rest.first() else {
                let why = format!("{function}() expects exactly {} arguments, {} given", place, place - 1);
                return refused(b"argumentcounterror", why);
            };
            into.column = usize::try_from(crate::compiled::int(column)).unwrap_or(usize::MAX);
        }
        FETCH_CLASS if mode & FETCH_CLASSTYPE == 0 => {
            into.class = string(rest.first());
            if let Some(Mixed::Array(held)) = rest.get(1) {
                into.arguments = held.iter().map(|(_, value)| value).collect();
            }
        }
        FETCH_INTO => into.object = rest.first().cloned(),
        _ => {}
    }
    *query.into.borrow_mut() = into;

    true
}

on_statement!(set_fetch_mode, |query: &Query, _, rest| {
    Mixed::Bool(fetch_as(query, rest, "PDOStatement::setFetchMode", 2))
});

on_statement!(fetch, |query: &Query, object: &Mixed, rest| {
    let mut into = query.into.borrow().clone();
    let mode = int(rest.first(), FETCH_DEFAULT);
    if mode != FETCH_DEFAULT {
        into.mode = mode;
    }
    let mode = match into.mode & !FLAGS {
        FETCH_DEFAULT => query.database.settings.get().fetch & !FLAGS,
        mode => mode,
    };
    if mode == FETCH_LAZY {
        let read = stepped(query, "PDOStatement::fetch");

        return if read { lazy(query, object) } else { Mixed::Bool(false) };
    }

    row(query, &into, 0, "PDOStatement::fetch").unwrap_or(Mixed::Bool(false))
});

on_statement!(fetch_column, |query: &Query, _, rest| {
    let column = int(rest.first(), 0);
    if !stepped(query, "PDOStatement::fetchColumn") {
        return Mixed::Bool(false);
    }
    let Some(column) = usize::try_from(column).ok().filter(|&column| column < query.statement.columns()) else {
        assert!(names::raise(b"valueerror", "Invalid column index"), "a column is out of range");
        return Mixed::Bool(false);
    };

    value_of(query, column)
});

on_statement!(fetch_object, |query: &Query, _, rest| {
    let class = match rest.first() {
        None | Some(Mixed::Null) => b"stdClass".to_vec(),
        other => string(other),
    };
    let arguments: Vec<Mixed> = match rest.get(1) {
        Some(Mixed::Array(held)) => held.iter().map(|(_, value)| value).collect(),
        _ => Vec::new(),
    };
    if !stepped(query, "PDOStatement::fetchObject") {
        return Mixed::Bool(false);
    }

    instance(query, &class, &arguments, false, 0).unwrap_or(Mixed::Bool(false))
});

fn all(query: &Query, arguments: &[Mixed]) -> Mixed {
    let function = "PDOStatement::fetchAll";
    let mut into = query.into.borrow().clone();
    let mut mode = int(arguments.first(), FETCH_DEFAULT);
    if mode == FETCH_DEFAULT {
        mode = into.mode;
    }
    into.mode = mode;
    if mode & !FLAGS == FETCH_LAZY {
        let why = "PDOStatement::fetchAll(): Argument #1 ($mode) PDO::FETCH_LAZY cannot be used with \
                   PDOStatement::fetchAll()";
        assert!(names::raise(b"valueerror", why), "{why}");

        return Mixed::Null;
    }
    let rest = arguments.get(1..).unwrap_or_default();
    let mut call = None;
    match mode & !FLAGS {
        FETCH_COLUMN => {
            if let Some(column) = rest.first() {
                into.column = usize::try_from(crate::compiled::int(column)).unwrap_or(usize::MAX);
            }
        }
        FETCH_CLASS if mode & FETCH_CLASSTYPE == 0 => {
            if let Some(class) = rest.first() {
                into.class = text_of(class, &mut names::warn);
                into.arguments = match rest.get(1) {
                    Some(Mixed::Array(held)) => held.iter().map(|(_, value)| value).collect(),
                    _ => Vec::new(),
                };
            }
        }
        FETCH_FUNC => call = rest.first().cloned(),
        _ => {}
    }
    let mut rows = Array::new();
    let gathered = mode & (FETCH_GROUP | FETCH_UNIQUE);
    let pairs = mode & !FLAGS == FETCH_KEY_PAIR;
    let grouped = mode & FETCH_GROUP != 0;
    let unique = mode & FETCH_UNIQUE == FETCH_UNIQUE;
    let columns_only = mode & !FLAGS == FETCH_COLUMN;
    loop {
        if let Some(callable) = &call {
            if !stepped(query, function) {
                break;
            }
            let values = (0..query.statement.columns()).map(|column| value_of(query, column)).collect();
            let Some(given) = names::call_value(callable, values) else {
                assert!(names::raise(b"typeerror", "A value of this type is not callable"), "not callable");
                break;
            };
            rows.push(given);
            if throw::throwing() {
                break;
            }
            continue;
        }
        if gathered != 0 {
            // The first column keys the row, and the rest of it is the row.
            if !stepped(query, function) {
                break;
            }
            let key = key_of(text_of(&value_of(query, 0), &mut names::warn));
            query.waiting.set(true);
            let first = if columns_only && into.column > 0 { into.column } else { 1 };
            let Some(value) = row(query, &into, first, function) else {
                break;
            };
            if unique {
                rows.insert(key, value);
            } else if grouped {
                let mut held = match rows.get(&key) {
                    Some(Mixed::Array(held)) => held,
                    _ => Array::new(),
                };
                held.push(value);
                rows.insert(key, Mixed::Array(held));
            }
            continue;
        }
        let Some(value) = row(query, &into, 0, function) else {
            break;
        };
        match value {
            Mixed::Array(pair) if pairs => {
                for (key, value) in pair.iter() {
                    rows.insert(key, value);
                }
            }
            value => {
                rows.push(value);
            }
        }
    }

    Mixed::Array(rows)
}

on_statement!(fetch_all, |query: &Query, _, rest| all(query, rest));

fn advance(query: &Query) {
    let into = query.into.borrow().clone();
    let next = row(query, &into, 0, "PDOStatement::fetch").unwrap_or(Mixed::Bool(false));
    query.current.borrow_mut().0 = next;
}

on_statement!(iterator, |_: &Query, object: &Mixed, _| {
    let Mixed::Object(statement) = object else {
        return Mixed::Null;
    };

    Mixed::Object(Reference::built_in(&ITERATOR, Walked(statement.clone())))
});

/// What a method of the iterator does with its statement.
///
/// # Safety
///
/// As `passed`, the first value an iterator.
unsafe fn walking(arguments: *const Words, count: usize, answer: fn(&Query) -> Mixed) -> Words {
    let held = |walked: &Walked, _: &Mixed, _: &[Mixed]| {
        walked.0.held_by::<Box<Query>>(&STATEMENT).map_or(Mixed::Null, |query| answer(query))
    };

    // SAFETY: the caller's contract above.
    unsafe { method::<Walked>(&ITERATOR, arguments, count, held) }
}

macro_rules! on_iterator {
    ($name:ident, $answer:expr) => {
        unsafe extern "C" fn $name(_: *const c_void, arguments: *const Words, count: usize) -> Words {
            // SAFETY: a method's call passes its arguments so.
            unsafe { walking(arguments, count, $answer) }
        }
    };
}

on_iterator!(rewind, |query| {
    query.current.borrow_mut().1 = 0;
    advance(query);

    Mixed::Null
});
on_iterator!(valid, |query| Mixed::Bool(!matches!(query.current.borrow().0, Mixed::Bool(false))));
on_iterator!(current, |query| query.current.borrow().0.clone());
on_iterator!(key, |query| Mixed::Int(query.current.borrow().1));
on_iterator!(next, |query| {
    query.current.borrow_mut().1 += 1;
    advance(query);

    Mixed::Null
});

on_statement!(column_meta, |query: &Query, _, rest| {
    let column = int(rest.first(), 0);
    if column < 0 {
        let why = "PDOStatement::getColumnMeta(): Argument #1 ($column) must be greater than or equal to 0";
        assert!(names::raise(b"valueerror", why), "{why}");
        return Mixed::Bool(false);
    }
    let column = usize::try_from(column).unwrap_or(usize::MAX);
    if column >= query.statement.columns() || (!query.waiting.get() && query.over.get()) {
        return Mixed::Bool(false);
    }
    let (native, declared, kind) = match query.statement.value(column) {
        Value::Null => ("null", None, PARAM_NULL),
        Value::Int(_) => ("integer", None, PARAM_INT),
        Value::Float(_) => ("double", None, PARAM_STR),
        Value::Text(_) => ("string", None, PARAM_STR),
        Value::Blob(_) => ("string", Some("blob"), PARAM_STR),
    };
    let mut told = Array::new();
    let mut tell = |name: &str, value: Mixed| told.insert(Key::Text(Text::new(name.as_bytes().to_vec())), value);
    tell("native_type", Mixed::text(native.as_bytes()));
    tell("pdo_type", Mixed::Int(kind));
    if let Some(declared_type) = query.statement.declared(column) {
        tell("sqlite:decl_type", Mixed::text(&declared_type));
    }
    if let Some(table) = query.statement.table(column) {
        tell("table", Mixed::text(&table));
    }
    let flags = declared.map(|flag| Mixed::text(flag.as_bytes()));
    tell("flags", Mixed::Array(Array::list(flags)));
    tell("name", Mixed::text(&name_of(query, column)));
    tell("len", Mixed::Int(-1));
    tell("precision", Mixed::Int(0));

    Mixed::Array(told)
});
