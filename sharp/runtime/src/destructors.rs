//! PHP's `__destruct`, which an object runs as its last holder goes, as the cycle collector finds it in a cycle that
//! nothing else holds, or else as the program or the request ends.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ptr::NonNull;

use crate::hook::Hook;
use crate::mixed::Mixed;
use crate::names;
use crate::value::Header;
use crate::value::Reference;

/// The method PHP runs.
const DESTRUCT: &[u8] = b"__destruct";

thread_local! {
    /// Each object whose `__destruct` has yet to run, by PHP's number of it, the order PHP ends them in.
    static WAITING: RefCell<BTreeMap<u32, NonNull<Header>>> = const { RefCell::new(BTreeMap::new()) };
}

/// What the end of the program does with the objects whose `__destruct` has yet to run.
#[derive(Clone, Copy)]
struct Last {
    destruct: unsafe extern "C" fn(NonNull<Header>) -> bool,
    run: fn(),
    forget: fn(),
}

static LAST: Hook<Last> = Hook::new();

/// Has the object run its `__destruct` once, which its class declares.
pub fn arm(object: &Reference) {
    LAST.set(Last { destruct: sharp_destruct, run: run_all, forget: forget_all });
    if let Some(number) = object.arm() {
        let _ = WAITING.try_with(|waiting| waiting.borrow_mut().insert(number, object.object_pointer()));
    }
}

/// As [`arm`], as compiled code calls it once a new object's constructor has run.
///
/// # Safety
///
/// `object` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_arm(object: NonNull<Header>) -> names::Words {
    // SAFETY: the caller's contract above, and the holder taken here is never let go.
    arm(&std::mem::ManuallyDrop::new(unsafe { Reference::unheld(object) }));

    names::Words::default()
}

/// As [`sharp_destruct`], where an object of the program has one to run.
///
/// # Safety
///
/// As [`sharp_destruct`].
pub(crate) unsafe fn destruct(object: NonNull<Header>) -> bool {
    // SAFETY: the caller's contract above.
    LAST.get().is_some_and(|last| unsafe { (last.destruct)(object) })
}

/// Runs the object's `__destruct` where it has yet to run.
///
/// It says whether something holds the object after it, so the object is not to be freed. An exception that leaves the
/// method waits for the statement that let the object go to end, as one a `finally` throws.
///
/// # Safety
///
/// `object` is live, and its table frees it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_destruct(object: NonNull<Header>) -> bool {
    // SAFETY: the caller's contract above.
    let Some(number) = (unsafe { Reference::disarm(object) }) else {
        return false;
    };
    let _ = WAITING.try_with(|waiting| waiting.borrow_mut().remove(&number));
    // SAFETY: the object is live.
    let held = unsafe { Reference::hold(object) };
    // What was on its way out when the object lost its last holder goes on after the method.
    let thrown = crate::throw::taken_aside();
    let value = Mixed::Object(held.clone());
    let class = names::class_of(&value, b"");
    drop(names::invoke_method(DESTRUCT, vec![value], &class));
    let raised = crate::throw::taken_aside();
    if let Some(raised) = NonNull::new(raised.cast_mut().cast::<Header>()) {
        // SAFETY: what is thrown is an exception object, whose one holder waits with it.
        crate::cycles::sharp_pending_throw(unsafe { Reference::unheld(raised) });
    }
    crate::throw::put_back(thrown);

    held.let_go() > 0
}

/// Runs `__destruct` of every object that has yet to run it, in the order PHP numbered them.
///
/// Those one of them makes run theirs too. An exception no statement is left to take, or one that leaves a method here,
/// ends the program.
pub fn end() {
    if let Some(last) = LAST.get() {
        (last.run)();
    }
}

fn run_all() {
    loop {
        if let Some(raised) = crate::cycles::sharp_pending_take() {
            let raised = std::mem::ManuallyDrop::new(raised).object_pointer();
            crate::throw::put_back(raised.as_ptr().cast_const().cast());
            crate::throw::end_on_a_throw();
        }
        let first =
            WAITING.try_with(|waiting| waiting.borrow().first_key_value().map(|(_, object)| *object)).ok().flatten();
        let Some(object) = first else {
            return;
        };
        // SAFETY: an object leaves the list before it is freed.
        let held = unsafe { Reference::hold(object) };
        // SAFETY: as above.
        unsafe { sharp_destruct(object) };
        drop(held);
    }
}

/// Has no object left run its `__destruct` at the end, as PHP after a fatal error.
pub fn forget() {
    if let Some(last) = LAST.get() {
        (last.forget)();
    }
}

fn forget_all() {
    let _ = WAITING.try_with(|waiting| {
        for object in std::mem::take(&mut *waiting.borrow_mut()).into_values() {
            // SAFETY: an object leaves the list before it is freed.
            let _ = unsafe { Reference::disarm(object) };
        }
    });
}
