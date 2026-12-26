//! The rows of the signals a program catches and sends.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;

use super::Function;
use super::Given;
use super::at;
use super::call;
use super::int;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::process;
use crate::signal;
use crate::value::Key;
use crate::value::Text;

pub(super) const SIGNALS: &[(&str, Function)] = &[
    ("pcntl_signal(int $signal, $handler, ?bool $restart_syscalls=)", pcntl_signal),
    ("pcntl_signal_get_handler(int $signal)", |a| {
        let signal = int(at(a, 0));
        if !(1..process::SIGNALS).contains(&signal) {
            let why = format!(
                "pcntl_signal_get_handler(): Argument #1 ($signal) must be between 1 and {}",
                process::SIGNALS - 1
            );

            return Err((b"ValueError", why));
        }

        Ok(HANDLERS.with_borrow(|held| held.get(&signal).cloned()).unwrap_or(Mixed::Int(0)))
    }),
    ("pcntl_signal_dispatch()", |_| pcntl_signal_dispatch()),
    ("pcntl_get_last_error()", |_| Ok(Mixed::Int(LAST_ERROR.get()))),
    ("pcntl_errno()", |_| Ok(Mixed::Int(LAST_ERROR.get()))),
    ("posix_kill(int $process_id, int $signal)", |a| {
        let (process, sent) = (i32::try_from(int(at(a, 0))), i32::try_from(int(at(a, 1))));
        let done = process.ok().zip(sent.ok()).is_some_and(|(process, sent)| signal::kill(process, sent));

        Ok(Mixed::Bool(done))
    }),
];

thread_local! {
    /// What `pcntl_signal` was given for each signal.
    static HANDLERS: RefCell<HashMap<i64, Mixed>> = RefCell::new(HashMap::new());
    /// Whether a handler runs, so that no dispatch starts inside one.
    static DISPATCHING: Cell<bool> = const { Cell::new(false) };
    /// The system's number of why the last of these functions failed.
    static LAST_ERROR: Cell<i64> = const { Cell::new(0) };
}

fn pcntl_signal(a: &[Mixed]) -> Given {
    let (number, handler) = (int(at(a, 0)), at(a, 1));
    let refused = |why: String| Err((b"ValueError".as_slice(), format!("pcntl_signal(): Argument #{why}")));
    if number < 1 {
        return refused("1 ($signal) must be greater than or equal to 1".to_owned());
    }
    if number >= process::SIGNALS {
        return refused(format!("1 ($signal) must be less than {}", process::SIGNALS));
    }
    let action = match handler {
        Mixed::Int(0) => signal::Action::Default,
        Mixed::Int(1) => signal::Action::Ignore,
        Mixed::Int(_) => {
            return refused("2 ($handler) must be either SIG_DFL or SIG_IGN when an integer value is given".to_owned());
        }
        held if names::is_callable(held) => signal::Action::Catch,
        held => {
            LAST_ERROR.set(i64::from(libc::EINVAL));
            let given = names::type_name(held);
            let why = format!("pcntl_signal(): Argument #2 ($handler) must be of type callable|int, {given} given");

            return Err((b"TypeError", why));
        }
    };
    let restart = match a.get(2) {
        None | Some(Mixed::Null) => number != i64::from(libc::SIGALRM),
        Some(given) => given.to_bool(),
    };
    if let Err(error) = signal::handle(number as i32, action, restart) {
        LAST_ERROR.set(error.raw_os_error().map_or(0, i64::from));
        names::warn("pcntl_signal(): Error assigning signal");

        return Ok(Mixed::Bool(false));
    }
    let before = HANDLERS.with_borrow_mut(|held| held.insert(number, handler.clone()));
    // What it held is dropped with no borrow, since it may run a destructor.
    drop(before);

    Ok(Mixed::Bool(true))
}

/// Calls the handler of each signal caught, the oldest first, until one throws.
fn pcntl_signal_dispatch() -> Given {
    if DISPATCHING.replace(true) {
        return Ok(Mixed::Bool(true));
    }
    let mut answer = Ok(Mixed::Bool(true));
    while let Some(caught) = signal::take() {
        let handler = HANDLERS.with_borrow(|held| held.get(&caught.signal).cloned());
        let Some(handler) = handler.filter(|handler| !matches!(handler, Mixed::Int(_))) else {
            continue;
        };
        if let Err(thrown) = call(&handler, vec![Mixed::Int(caught.signal), Mixed::Array(told(caught))]) {
            answer = Err(thrown);
            break;
        }
    }
    DISPATCHING.set(false);

    answer
}

/// The second argument of a handler.
fn told(caught: signal::Caught) -> Array {
    let mut fields = vec![("signo", caught.signal), ("errno", caught.error), ("code", caught.code)];
    let signal = i32::try_from(caught.signal).unwrap_or_default();
    if signal == libc::SIGCHLD {
        fields.extend([("status", caught.status), ("pid", caught.process), ("uid", caught.user)]);
    } else if signal == libc::SIGUSR1 || signal == libc::SIGUSR2 || signal >= 32 {
        fields.extend([("pid", caught.process), ("uid", caught.user)]);
    }
    let mut array = Array::new();
    for (name, value) in fields {
        array.insert(Key::Text(Text::new(name.as_bytes().to_vec())), Mixed::Int(value));
    }

    array
}
