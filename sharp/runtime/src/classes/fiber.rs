//! Zend/zend_fibers.c's `Fiber`, a call on a stack of its own, which stops at `Fiber::suspend` from any depth and goes on
//! at `resume`. The stacks switch by the assembly PHP switches by, Zend/asm.

use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;

use crate::library::traces;
use crate::library::traces::Running;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

/// PHP's `fiber.stack_size` where a program sets none.
const STACK: usize = 2 * 1024 * 1024;

/// What a switch gives the side it goes to: how to go back, and what the switch passed.
#[repr(C)]
struct Transfer {
    context: *mut c_void,
    data: *const c_void,
}

unsafe extern "C" {
    #[link_name = "sharp_make_fcontext"]
    fn make_fcontext(top: *mut c_void, size: usize, run: unsafe extern "C" fn(Transfer) -> !) -> *mut c_void;
    #[link_name = "sharp_jump_fcontext"]
    fn jump_fcontext(context: *mut c_void, data: *const c_void) -> Transfer;
}

/// A mapped stack, whose lowest page no code may touch, so a call too deep faults.
struct Stack {
    base: *mut c_void,
    size: usize,
}

/// The most stacks a thread keeps for its next fibers once theirs ended: a generator runs on one, and mapping one
/// anew is three system calls and its page faults.
const SPARE: usize = 16;

thread_local! {
    static SPARES: RefCell<Vec<Mapping>> = const { RefCell::new(Vec::new()) };
}

/// A kept stack, which is unmapped with its thread.
struct Mapping {
    base: *mut c_void,
    size: usize,
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: the mapping is this value's alone, and no code runs on it.
        unsafe { libc::munmap(self.base, self.size) };
    }
}

impl Stack {
    fn new() -> Option<Self> {
        if let Some(spare) = SPARES.with_borrow_mut(Vec::pop) {
            let spare = ManuallyDrop::new(spare);

            return Some(Self { base: spare.base, size: spare.size });
        }
        // SAFETY: a call with no preconditions.
        let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok()?;
        let size = STACK + page;
        let (protection, flags) = (libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANON);
        // SAFETY: a new mapping, at no address of ours.
        let base = unsafe { libc::mmap(std::ptr::null_mut(), size, protection, flags, -1, 0) };
        if base == libc::MAP_FAILED {
            return None;
        }
        // SAFETY: the page is the mapping's first.
        let guarded = unsafe { libc::mprotect(base, page, libc::PROT_NONE) };
        // A stack with no guard is unmapped, and kept by nobody.
        if guarded != 0 {
            drop(Mapping { base, size });
        }

        (guarded == 0).then_some(Self { base, size })
    }

    /// The address past the stack's highest byte, which it grows down from.
    fn top(&self) -> *mut c_void {
        // SAFETY: one past the mapping's last byte.
        unsafe { self.base.byte_add(self.size) }
    }
}

impl Drop for Stack {
    fn drop(&mut self) {
        let mapping = Mapping { base: self.base, size: self.size };
        // A thread that ends keeps none.
        let _ = SPARES.try_with(|spares| {
            let mut spares = spares.borrow_mut();
            if spares.len() < SPARE {
                spares.push(mapping);
            }
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Ready,
    Running,
    Suspended,
    Returned,
    Threw,
}

struct Fiber {
    callable: Mixed,
    status: Cell<Status>,
    /// Where the next switch goes: into the fiber while it is suspended, and to who resumed it while it runs.
    context: Cell<*mut c_void>,
    stack: Cell<Option<Stack>>,
    /// What the last switch passed to the side that goes on.
    passed: RefCell<Mixed>,
    /// Whether what was passed is an exception to throw where the fiber stopped.
    throws: Cell<bool>,
    /// What `start` was given, which the fiber's first switch takes.
    arguments: RefCell<Vec<Mixed>>,
    returned: RefCell<Mixed>,
    /// The method that switched into it last, with its arguments, as a trace lists the call.
    called: RefCell<(&'static [u8], Array)>,
    /// What the functions of its stack keep for a trace, while another stack runs, and while it runs what the stack
    /// that resumed it keeps.
    kept: RefCell<traces::Stack>,
}

thread_local! {
    /// The fibers that run, each resumed by the one before it, the running one last.
    static RUNNING: RefCell<Vec<Reference>> = const { RefCell::new(Vec::new()) };
    /// Set by a fiber that switches out only for the calls of who resumed it, which that side leaves in `SEEN`.
    static WANTED: Cell<bool> = const { Cell::new(false) };
    static SEEN: RefCell<Option<Vec<Running>>> = const { RefCell::new(None) };
}

/// Adds what the running fiber was resumed by. No unwinder goes from one stack to another, so the fiber switches back to
/// who resumed it, which lists its own calls and switches in again. Nothing is kept for this until it is asked.
pub(crate) fn resumers(running: &mut Vec<Running>) {
    let Some(object) = RUNNING.with(|running| running.borrow().last().cloned()) else {
        return;
    };
    let this = fiber(&object);
    WANTED.set(true);
    // SAFETY: the context is who resumed the fiber, which waits in `go_on`.
    let back = names::keeping_site(|| unsafe { jump_fcontext(this.context.get(), std::ptr::null()) });
    this.context.set(back.context);
    let Some(seen) = SEEN.take() else {
        return;
    };
    let (name, arguments) = this.called.borrow().clone();
    let kept = Some((Mixed::Object(object.clone()), arguments));
    running.push(Running { name: name.into(), file: b"".into(), line: 0, instance: true, kept });
    running.extend(seen);
}

static TABLE: Table = Table::built_in::<Box<Fiber>>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: b"Fiber",
    table: &TABLE,
    make: construct,
    methods: &[
        (b"start", start),
        (b"resume", resume),
        (b"throw", throw),
        (b"getReturn", get_return),
        (b"isStarted", is_started),
        (b"isSuspended", is_suspended),
        (b"isRunning", is_running),
        (b"isTerminated", is_terminated),
    ],
    statics: &[(b"suspend", suspend), (b"getCurrent", get_current)],
};

fn fiber(object: &Reference) -> &Fiber {
    let Some(held) = object.held_by::<Box<Fiber>>(&TABLE) else {
        panic!("a method of Fiber runs on its object");
    };

    held
}

/// Throws PHP's `FiberError`, and gives what a call that threw gives.
fn refuse(message: &str) -> Mixed {
    assert!(names::raise(b"fibererror", message), "{message}");

    Mixed::Null
}

/// The values a call passes.
///
/// # Safety
///
/// `arguments` points at `count` values, and the call gives one holder of each.
unsafe fn passed(arguments: *const Words, count: usize) -> Vec<Mixed> {
    if count == 0 {
        return Vec::new();
    }
    // SAFETY: the caller's contract above.
    let words = unsafe { std::slice::from_raw_parts(arguments, count) };

    // SAFETY: as above.
    words.iter().map(|words| unsafe { words.take() }).collect()
}

/// What a method of `Fiber` does with its object and the other values its call passes.
///
/// # Safety
///
/// As `passed`, where the first value is a `Fiber`.
unsafe fn method(
    arguments: *const Words,
    count: usize,
    answer: impl FnOnce(&Reference, &Fiber, Vec<Mixed>) -> Mixed,
) -> Words {
    // SAFETY: the caller's contract above.
    let mut values = unsafe { passed(arguments, count) };
    assert!(!values.is_empty(), "a method of Fiber runs on its object");
    let Mixed::Object(object) = values.remove(0) else {
        panic!("a method of Fiber runs on its object");
    };

    Words::new(answer(&object, fiber(&object), values))
}

/// Where the function a fiber's stack starts at is, which a walk of that stack ends at.
pub(crate) fn first_function() -> usize {
    run as *const () as usize
}

/// Runs the fiber's call on its own stack, then leaves the stack for good.
unsafe extern "C" fn run(entered: Transfer) -> ! {
    // SAFETY: the first switch passes the fiber, which its place in `RUNNING` holds.
    let this = unsafe { &*entered.data.cast::<Fiber>() };
    this.context.set(entered.context);
    let arguments = this.arguments.take();
    let answer = names::call_value(&this.callable, arguments);
    let status = if crate::throw::throwing() { Status::Threw } else { Status::Returned };
    this.returned.replace(answer.unwrap_or(Mixed::Null));
    this.status.set(status);
    // SAFETY: the context is who resumed the fiber last, which waits in `go_on`.
    unsafe { jump_fcontext(this.context.get(), std::ptr::null()) };
    unreachable!("a fiber that ended is resumed by nothing");
}

/// Switches into the fiber until it suspends or ends, and gives what it suspended with, or null once it ended.
fn go_on(object: &Reference, this: &Fiber, method: &'static [u8], arguments: Array) -> Mixed {
    drop(this.called.replace((method, arguments)));
    this.status.set(Status::Running);
    RUNNING.with(|running| running.borrow_mut().push(object.clone()));
    let data = std::ptr::from_ref(this).cast();
    loop {
        this.kept.borrow_mut().swap();
        // SAFETY: the context is the fiber's, which is ready or waits in `suspend` or `resumers`.
        let back = names::keeping_site(|| unsafe { jump_fcontext(this.context.get(), data) });
        this.context.set(back.context);
        this.kept.borrow_mut().swap();
        if !WANTED.take() {
            break;
        }
        // The calls listed here are those of the stack that resumed it, so its fiber is the running one meanwhile.
        let running = RUNNING.with(|running| running.borrow_mut().pop());
        let seen = traces::running();
        RUNNING.with(|held| held.borrow_mut().extend(running));
        SEEN.replace(seen);
    }
    drop(this.called.replace((b"", Array::new())));
    let left = RUNNING.with(|running| running.borrow_mut().pop());
    drop(left);
    match this.status.get() {
        Status::Returned | Status::Threw => {
            drop(this.stack.take());

            Mixed::Null
        }
        _ => this.passed.replace(Mixed::Null),
    }
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: what makes an object takes the values as a call does.
    let callable = unsafe { passed(arguments, count) }.into_iter().next().unwrap_or(Mixed::Null);
    if !matches!(callable, Mixed::Object(_) | Mixed::String(_) | Mixed::Array(_)) {
        let message = format!(
            "Fiber::__construct(): Argument #1 ($callback) must be of type callable, {} given",
            names::type_name(&callable)
        );
        assert!(names::raise(b"typeerror", &message), "{message}");

        return Words::default();
    }
    let fiber = Box::new(Fiber {
        callable,
        status: Cell::new(Status::Ready),
        context: Cell::new(std::ptr::null_mut()),
        stack: Cell::new(None),
        passed: RefCell::new(Mixed::Null),
        throws: Cell::new(false),
        arguments: RefCell::new(Vec::new()),
        returned: RefCell::new(Mixed::Null),
        called: RefCell::new((b"", Array::new())),
        kept: RefCell::new(traces::Stack::new()),
    });

    Words::new(Mixed::Object(Reference::built_in(&TABLE, fiber)))
}

unsafe extern "C" fn start(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |object: &Reference, this: &Fiber, values: Vec<Mixed>| started(object, this, values);

    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

/// Starts a fiber, which runs until it first suspends.
fn started(object: &Reference, this: &Fiber, values: Vec<Mixed>) -> Mixed {
    if this.status.get() != Status::Ready {
        return refuse("Cannot start a fiber that has already been started");
    }
    let Some(stack) = Stack::new() else {
        return refuse("Fiber stack allocate failed: no memory left");
    };
    // SAFETY: the stack is mapped, and lives while the fiber may run.
    this.context.set(unsafe { make_fcontext(stack.top(), STACK, run) });
    this.stack.set(Some(stack));
    let arguments = Array::list(values.iter().cloned());
    this.arguments.replace(values);

    go_on(object, this, b"Fiber::start", arguments)
}

/// What a compiled generator does with the fiber its function runs on, with no call by name: starts it, goes on with
/// it, or throws in it. Gives what it suspended with.
#[must_use]
pub fn start_with(object: &Reference, arguments: Vec<Mixed>) -> Mixed {
    started(object, fiber(object), arguments)
}

/// Goes on with the suspended fiber, whose `suspend` gives the value, or throws it.
#[must_use]
pub fn go_on_with(object: &Reference, value: Mixed, throws: bool) -> Mixed {
    resumed(object, fiber(object), vec![value], throws)
}

/// What the fiber's function returned, once it ended.
#[must_use]
pub fn ended_with(object: &Reference) -> Option<Mixed> {
    let this = fiber(object);

    matches!(this.status.get(), Status::Returned | Status::Threw).then(|| this.returned.borrow().clone())
}

/// Goes on with a suspended fiber, whose `suspend` gives the value, or throws it.
fn resumed(object: &Reference, this: &Fiber, values: Vec<Mixed>, throws: bool) -> Mixed {
    if this.status.get() != Status::Suspended {
        return refuse("Cannot resume a fiber that is not suspended");
    }
    let method: &[u8] = if throws { b"Fiber::throw" } else { b"Fiber::resume" };
    let arguments = Array::list(values.iter().cloned());
    this.passed.replace(values.into_iter().next().unwrap_or(Mixed::Null));
    this.throws.set(throws);

    go_on(object, this, method, arguments)
}

unsafe extern "C" fn resume(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |object: &Reference, this: &Fiber, values: Vec<Mixed>| resumed(object, this, values, false);

    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

unsafe extern "C" fn throw(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |object: &Reference, this: &Fiber, values: Vec<Mixed>| resumed(object, this, values, true);

    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

unsafe extern "C" fn suspend(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let value = unsafe { passed(arguments, count) }.into_iter().next().unwrap_or(Mixed::Null);

    pause(value)
}

/// Suspends the running fiber with the value, and gives what it is resumed with.
///
/// # Panics
///
/// Panics where what `Fiber::throw` gave is no `Throwable`.
#[must_use]
pub fn pause(value: Mixed) -> Words {
    let Some(object) = RUNNING.with(|running| running.borrow().last().cloned()) else {
        return Words::new(refuse("Cannot suspend outside of a fiber"));
    };
    let this = fiber(&object);
    this.passed.replace(value);
    this.status.set(Status::Suspended);
    // SAFETY: the context is who resumed the fiber, which waits in `go_on`.
    let back = names::keeping_site(|| unsafe { jump_fcontext(this.context.get(), std::ptr::null()) });
    this.context.set(back.context);
    let given = this.passed.replace(Mixed::Null);
    if this.throws.replace(false) {
        assert!(names::throw(given), "Fiber::throw() takes a Throwable");

        return Words::default();
    }

    Words::new(given)
}

unsafe extern "C" fn get_current(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    drop(unsafe { passed(arguments, count) });
    let current = RUNNING.with(|running| running.borrow().last().cloned());

    Words::new(current.map_or(Mixed::Null, Mixed::Object))
}

unsafe extern "C" fn get_return(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |_: &Reference, this: &Fiber, _: Vec<Mixed>| {
        let why = match this.status.get() {
            Status::Returned => return this.returned.borrow().clone(),
            Status::Threw => "The fiber threw an exception",
            Status::Ready => "The fiber has not been started",
            Status::Running | Status::Suspended => "The fiber has not returned",
        };

        refuse(&format!("Cannot get fiber return value: {why}"))
    };

    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

/// Answers whether the fiber's status is one the test takes.
///
/// # Safety
///
/// As `method`.
unsafe fn is(arguments: *const Words, count: usize, test: fn(Status) -> bool) -> Words {
    // SAFETY: the caller's contract above.
    unsafe { method(arguments, count, |_, this, _| Mixed::Bool(test(this.status.get()))) }
}

unsafe extern "C" fn is_started(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe { is(arguments, count, |status| status != Status::Ready) }
}

unsafe extern "C" fn is_suspended(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe { is(arguments, count, |status| status == Status::Suspended) }
}

unsafe extern "C" fn is_running(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe { is(arguments, count, |status| status == Status::Running) }
}

unsafe extern "C" fn is_terminated(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe { is(arguments, count, |status| matches!(status, Status::Returned | Status::Threw)) }
}
