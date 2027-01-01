//! What a compiled function that asks for its arguments is told of them.

use std::cell::RefCell;
use std::mem::ManuallyDrop;

use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::Words;
use crate::value::Key;

thread_local! {
    /// The count the call being made gives, and the arguments past the parameters, until the function takes them.
    static GIVEN: RefCell<Option<(i64, Array)>> = const { RefCell::new(None) };
    /// What the last call by name passed, until the wrapper of its function says it.
    static NAMED: RefCell<Option<(i64, Array)>> = const { RefCell::new(None) };
}

/// Keeps how many arguments a call by name passed, and those past the parameters.
pub(crate) fn passed_by_name(count: i64, past: Array) {
    NAMED.with_borrow_mut(|named| *named = Some((count, past)));
}

/// Says what a call by name gives the function its wrapper calls next. `count` is what the wrapper passes on, which a
/// call that kept nothing gave.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_arguments_give_named(count: i64) -> bool {
    let named = NAMED.with_borrow_mut(Option::take).unwrap_or_else(|| (count, Array::new()));
    GIVEN.with_borrow_mut(|given| *given = Some(named));

    true
}

/// Says what a call that spreads `spread` gives: `ordered` holds it by the parameters' positions, `fixed` of them
/// before a variadic one.
///
/// # Safety
///
/// `ordered` points at what `sharp_spread` gave.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_arguments_give_spread(
    spread: ManuallyDrop<Array>,
    ordered: *const Words,
    fixed: i64,
    variadic: bool,
) -> bool {
    // SAFETY: the caller's contract above.
    let ordered = unsafe { &*ordered };
    let positional = spread.iter().filter(|(key, _)| matches!(key, Key::Word(_))).count();
    let mut count = i64::try_from(positional).unwrap_or(i64::MAX);
    if positional < spread.len()
        && let Mixed::Array(ordered) = &*ordered.lent()
    {
        // An argument by name counts the parameters before it, which take their defaults.
        let highest = (0..fixed).rev().find(|&at| ordered.get(&Key::Word(at)).is_some());
        count = count.max(highest.map_or(0, |at| at + 1));
    }
    let mut past = Array::new();
    if !variadic {
        let beyond = usize::try_from(fixed).unwrap_or(usize::MAX);
        for (_, value) in spread.iter().filter(|(key, _)| matches!(key, Key::Word(_))).skip(beyond) {
            past.push(value);
        }
    }
    GIVEN.with_borrow_mut(|given| *given = Some((count, past)));

    true
}

/// Says what the call that follows gives.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_arguments_give(count: i64, past: ManuallyDrop<Array>) -> bool {
    GIVEN.with_borrow_mut(|given| *given = Some((count, Array::clone(&past))));

    true
}

/// What the call of this function gave: its count, then each argument past the parameters. A call that said nothing
/// gave each parameter.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_arguments_take(parameters: i64) -> Array {
    let (count, past) = GIVEN.with_borrow_mut(Option::take).unwrap_or_else(|| (parameters, Array::new()));
    let mut told = Array::list([Mixed::Int(count)]);
    for (_, value) in past.iter() {
        told.push(value);
    }

    told
}

/// PHP's `func_num_args`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_arguments_count(told: ManuallyDrop<Array>) -> i64 {
    match told.get(&Key::Word(0)) {
        Some(Mixed::Int(count)) => count,
        _ => 0,
    }
}

/// PHP's `func_get_args`: the parameters the call gave, as they are now, then what it gave past them.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_arguments_all(told: ManuallyDrop<Array>, parameters: ManuallyDrop<Array>) -> Array {
    let count = usize::try_from(sharp_arguments_count(ManuallyDrop::new(Array::clone(&told)))).unwrap_or(0);
    let mut all = Array::new();
    for (_, value) in parameters.iter().take(count).chain(told.iter().skip(1)) {
        all.push(value);
    }

    all
}

/// PHP's `func_get_arg`. A position it refuses is thrown, and the result is null.
///
/// # Panics
///
/// Where the program holds no `ValueError` to throw.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_arguments_at(
    told: ManuallyDrop<Array>,
    parameters: ManuallyDrop<Array>,
    position: i64,
) -> Words {
    let all = sharp_arguments_all(told, parameters);
    let why = if position < 0 {
        "must be greater than or equal to 0"
    } else if let Some(value) = all.get(&Key::Word(position)) {
        return Words::new(value);
    } else {
        "must be less than the number of the arguments passed to the currently executed function"
    };
    let why = format!("func_get_arg(): Argument #1 ($position) {why}");
    assert!(names::raise(b"valueerror", &why), "{why}");

    Words::default()
}
