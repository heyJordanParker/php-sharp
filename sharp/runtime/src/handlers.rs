//! PHP's error and exception handlers and its autoloaders and shutdown functions, which a program sets while it runs.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::Write as _;

use crate::console;
use crate::ending;
use crate::hook::Hook;
use crate::ini;
use crate::mixed;
use crate::mixed::Mixed;
use crate::names;
use crate::names::Kept;

pub const E_WARNING: i64 = 2;
pub const E_NOTICE: i64 = 8;
pub const E_DEPRECATED: i64 = 8192;
pub const E_USER_ERROR: i64 = 256;
pub const E_USER_WARNING: i64 = 512;
pub const E_USER_NOTICE: i64 = 1024;
pub const E_USER_DEPRECATED: i64 = 0x4000;

thread_local! {
    /// Each error handler set and the levels it takes, the one in use last. A null one takes nothing.
    static ERRORS: RefCell<Vec<(Mixed, i64)>> = const { RefCell::new(Vec::new()) };
    /// Each exception handler set, the one in use last.
    static EXCEPTIONS: RefCell<Vec<Mixed>> = const { RefCell::new(Vec::new()) };
    /// Whether the functions `register_shutdown_function` was given are running.
    static SHUTTING: Cell<bool> = const { Cell::new(false) };
    /// What `register_shutdown_function` was given that has yet to run, each with its arguments.
    static SHUTDOWN: RefCell<VecDeque<(Kept, Vec<Mixed>)>> = const { RefCell::new(VecDeque::new()) };
    /// What `spl_autoload_register` was given, in the order PHP asks them.
    static LOADERS: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) };
    /// The classes being loaded, none of which PHP loads again meanwhile.
    static LOADING: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
    /// What `error_get_last` tells of the last error no handler took.
    static LAST: RefCell<Option<Reported>> = const { RefCell::new(None) };
    /// Whether an error handler runs, during which PHP has none.
    static HANDLING: Cell<bool> = const { Cell::new(false) };
    /// Whether any of the above but the autoloaders was written since a request last took them off the thread.
    static WRITTEN: Cell<bool> = const { Cell::new(false) };
}

/// Runs what `register_shutdown_function` was given.
static AT_SHUTDOWN: Hook<fn()> = Hook::new();

/// Gives the exception no code catches to the handler `set_exception_handler` was given.
static ON_EXCEPTION: Hook<fn(&dyn Fn() -> Mixed)> = Hook::new();

/// Takes an error's level, message, file and line, and says whether it took it.
type Handles = fn(i64, &str, &[u8], i64) -> bool;

/// Gives an error to the handler `set_error_handler` was given.
static ON_ERROR: Hook<Handles> = Hook::new();

/// The handlers and shutdown functions one request has set. The autoloaders are the thread's, which every request
/// loads by.
#[derive(Default)]
pub struct Handlers(Option<Box<Written>>);

#[derive(Default)]
struct Written {
    errors: Vec<(Mixed, i64)>,
    exceptions: Vec<Mixed>,
    shutting: bool,
    shutdown: VecDeque<(Kept, Vec<Mixed>)>,
    loading: Vec<Vec<u8>>,
    last: Option<Reported>,
    handling: bool,
}

/// Takes the running request's handlers off the thread.
#[must_use]
pub fn take() -> Handlers {
    if !WRITTEN.replace(false) {
        return Handlers(None);
    }

    Handlers(Some(Box::new(Written {
        errors: ERRORS.take(),
        exceptions: EXCEPTIONS.take(),
        shutting: SHUTTING.take(),
        shutdown: SHUTDOWN.take(),
        loading: LOADING.take(),
        last: LAST.take(),
        handling: HANDLING.take(),
    })))
}

/// Gives the thread the handlers of the request that runs again.
pub fn put(handlers: Handlers) {
    // Another request may have left some of its own.
    if handlers.0.is_none() && !WRITTEN.get() {
        return;
    }
    WRITTEN.set(handlers.0.is_some());
    let handlers = handlers.0.map(|written| *written).unwrap_or_default();
    ERRORS.set(handlers.errors);
    EXCEPTIONS.set(handlers.exceptions);
    SHUTTING.set(handlers.shutting);
    SHUTDOWN.set(handlers.shutdown);
    LOADING.set(handlers.loading);
    LAST.set(handlers.last);
    HANDLING.set(handlers.handling);
}

/// An error as PHP keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reported {
    pub level: i64,
    pub message: Vec<u8>,
    pub file: Vec<u8>,
    pub line: i64,
}

/// PHP's `error_get_last`.
#[must_use]
pub fn error_get_last() -> Option<Reported> {
    LAST.with_borrow(Clone::clone)
}

/// PHP's `error_clear_last`.
pub fn error_clear_last() {
    LAST.set(None);
}

/// PHP's `get_error_handler`.
#[must_use]
pub fn get_error_handler() -> Mixed {
    ERRORS.with_borrow(|set| set.last().map_or(Mixed::Null, |(handler, _)| handler.clone()))
}

/// PHP's `set_error_handler`, which gives the handler it takes the place of.
#[must_use = "PHP gives the handler it replaces"]
pub fn set_error_handler(handler: Mixed, levels: i64) -> Mixed {
    let was = get_error_handler();
    ON_ERROR.set(handle_error);
    WRITTEN.set(true);
    ERRORS.with_borrow_mut(|set| set.push((handler, levels)));

    was
}

/// PHP's `restore_error_handler`.
pub fn restore_error_handler() {
    // The handler drops once the list is free again, since its destructor may set one.
    let dropped = ERRORS.with_borrow_mut(Vec::pop);
    drop(dropped);
}

/// PHP's `get_exception_handler`.
#[must_use]
pub fn get_exception_handler() -> Mixed {
    EXCEPTIONS.with_borrow(|set| set.last().cloned().unwrap_or(Mixed::Null))
}

/// PHP's `set_exception_handler`, which gives the handler it takes the place of.
#[must_use = "PHP gives the handler it replaces"]
pub fn set_exception_handler(handler: Mixed) -> Mixed {
    let was = get_exception_handler();
    ON_EXCEPTION.set(handle);
    WRITTEN.set(true);
    EXCEPTIONS.with_borrow_mut(|set| set.push(handler));

    was
}

/// PHP's `restore_exception_handler`.
pub fn restore_exception_handler() {
    let dropped = EXCEPTIONS.with_borrow_mut(Vec::pop);
    drop(dropped);
}

/// Gives an error of `level` to the handler that takes it, and otherwise writes it as PHP does, where
/// `error_reporting` asks for its level.
pub fn report(level: i64, message: &str, file: &[u8], line: i64) {
    if !HANDLING.get() && ON_ERROR.get().is_some_and(|handle| handle(level, message, file, line)) {
        return;
    }
    let reported = Reported { level, message: message.as_bytes().to_vec(), file: file.to_vec(), line };
    WRITTEN.set(true);
    LAST.set(Some(reported));
    if ini::error_reporting(None) & level == 0 {
        return;
    }
    let kind = match level {
        E_NOTICE | E_USER_NOTICE => "Notice",
        E_DEPRECATED | E_USER_DEPRECATED => "Deprecated",
        _ => "Warning",
    };
    console::log(|output| {
        write!(output, "\n{kind}: {message} in ")?;
        output.write_all(file)?;
        writeln!(output, " on line {line}")
    });
}

fn handle_error(level: i64, message: &str, file: &[u8], line: i64) -> bool {
    let handler = ERRORS.with_borrow(|set| {
        set.last()
            .filter(|(handler, levels)| !matches!(handler, Mixed::Null) && levels & level != 0)
            .map(|(handler, _)| handler.clone())
    });
    let Some(handler) = handler else {
        return false;
    };
    WRITTEN.set(true);
    HANDLING.set(true);
    let given = vec![Mixed::Int(level), Mixed::text(message.as_bytes()), Mixed::text(file), Mixed::Int(line)];
    let answer = names::call_value(&handler, given);
    HANDLING.set(false);

    // Only `false` asks for PHP's own report.
    crate::throw::throwing() || !matches!(answer, Some(Mixed::Bool(false)))
}

/// Gives the exception no code catches to the handler set for it, and ends the program as PHP does once the handler
/// returns. It returns where no handler is set.
pub(crate) fn uncaught(exception: &dyn Fn() -> Mixed) {
    if let Some(handle) = ON_EXCEPTION.get() {
        handle(exception);
    }
}

fn handle(exception: &dyn Fn() -> Mixed) {
    // The handler leaves the list, so an exception it throws is not its to take.
    let handler = EXCEPTIONS.with_borrow_mut(Vec::pop);
    let Some(handler) = handler.filter(|handler| !matches!(handler, Mixed::Null)) else {
        return;
    };
    drop(names::call_value(&handler, vec![exception()]));
    if crate::throw::throwing() {
        return;
    }
    sharp_shutdown();
    #[expect(clippy::exit, reason = "PHP ends the program once the handler of an uncaught exception returns")]
    std::process::exit(0);
}

/// PHP's `spl_autoload_register`, which keeps one of each loader.
pub fn register_loader(loader: Mixed, first: bool) {
    let loader = Kept::new(loader);
    LOADERS.with_borrow_mut(|loaders| {
        if loaders.iter().any(|held| same(&held.callable, &loader.callable)) {
            return;
        }
        let place = if first { 0 } else { loaders.len() };
        loaders.insert(place, loader);
    });
}

/// PHP's `spl_autoload_unregister`: whether the loader was registered, which it no longer is.
#[must_use]
pub fn unregister_loader(loader: &Mixed) -> bool {
    let dropped = LOADERS.with_borrow_mut(|loaders| {
        let place = loaders.iter().position(|held| same(&held.callable, loader))?;

        Some(loaders.remove(place))
    });

    dropped.is_some()
}

/// PHP's `spl_autoload_functions`.
#[must_use]
pub fn loaders() -> Vec<Mixed> {
    LOADERS.with_borrow(|loaders| loaders.iter().map(|loader| loader.callable.clone()).collect())
}

/// Whether two callables are the same one.
fn same(first: &Mixed, second: &Mixed) -> bool {
    match (first, second) {
        (Mixed::Object(first), Mixed::Object(second)) => first.object() == second.object(),
        (Mixed::Array(first), Mixed::Array(second)) => {
            first.len() == second.len() && first.entries().zip(second.entries()).all(|(a, b)| same(&a.1, &b.1))
        }
        (Mixed::String(first), Mixed::String(second)) => first.eq_ignore_ascii_case(second),
        _ => false,
    }
}

/// Asks each loader for the class of the name, until the program declares it or one throws.
pub fn load_class(name: &[u8]) {
    names::run_file(name);
    // A program with no loader pays no more than this.
    if LOADERS.with_borrow(Vec::is_empty) || names::knows(name) {
        return;
    }
    let folded = name.to_ascii_lowercase();
    if LOADING.with_borrow(|loading| loading.contains(&folded)) {
        return;
    }
    WRITTEN.set(true);
    LOADING.with_borrow_mut(|loading| loading.push(folded));
    for loader in LOADERS.with_borrow(Clone::clone) {
        drop(loader.call(vec![Mixed::text(name)]));
        if crate::throw::throwing() || names::knows(name) {
            break;
        }
    }
    LOADING.with_borrow_mut(Vec::pop);
}

/// PHP's `exit`: writes a text, or takes a number as the status.
///
/// It then ends the program, after its shutdown functions.
/// A program that answers requests ends the request: it returns with what ends it on its way out, for the caller to
/// leave with. Inside a shutdown function it ends the run of them.
pub fn exit(status: &Mixed) {
    let code = match status {
        Mixed::String(_) | Mixed::Object(_) => {
            let text = mixed::text_of(status, &mut |_| {});
            console::write(|output| output.write_all(&text));
            0
        }
        Mixed::Int(code) => *code,
        Mixed::Bool(code) => i64::from(*code),
        _ => 0,
    };
    if SHUTTING.get() {
        SHUTDOWN.with_borrow_mut(VecDeque::clear);
    }
    if ending::serving() {
        ending::set_exiting(true);
        crate::throw::raise_ending();
        return;
    }
    sharp_shutdown();
    #[expect(clippy::exit, reason = "PHP's `exit` ends the program")]
    std::process::exit(i32::try_from(code).unwrap_or_default());
}

/// PHP's `register_shutdown_function`.
pub fn register_shutdown(function: Mixed, arguments: Vec<Mixed>) {
    AT_SHUTDOWN.set(run_shutdown);
    WRITTEN.set(true);
    SHUTDOWN.with_borrow_mut(|functions| functions.push_back((Kept::new(function), arguments)));
}

fn run_shutdown() {
    while let Some((function, arguments)) = SHUTDOWN.with_borrow_mut(VecDeque::pop_front) {
        drop(function.call(arguments));
        // One that throws ends the run of them, as an exception no code catches.
        if crate::throw::throwing() {
            break;
        }
    }
}

/// Ends a program as PHP does: it runs the shutdown functions in the order they were registered, those one of them
/// registers too, and then writes what the output buffers still hold.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_shutdown() {
    WRITTEN.set(true);
    SHUTTING.set(true);
    if let Some(run) = AT_SHUTDOWN.get() {
        run();
    }
    crate::destructors::end();
    while let Some(held) = console::ob_get_clean() {
        console::write(|output| output.write_all(&held));
    }
    // A request's output is its response, so only a console program has some there. With standard output closed, there is
    // nothing to tell it.
    if !crate::ending::serving() {
        let _ = std::io::stdout().flush();
    }
    SHUTTING.set(false);
}
