//! What runs after the page's program started: the handlers of its events, and the `async` calls that wait.
//!
//! After each of them the page is drawn again, so it shows what they changed.

use std::cell::Cell;
use std::cell::RefCell;
use std::mem::ManuallyDrop;

use super::page;
use crate::json::fields_of;
use crate::throw::describe;
use crate::value::Keyed;
use crate::value::Reference;
use crate::value::Text;

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Milliseconds since the page was opened.
    safe fn now() -> f64;
    /// Calls `sharp_wake` once the milliseconds have passed, in place of the call asked for before.
    safe fn wake_in(milliseconds: f64);
    /// Writes an error to the browser's console.
    safe fn fail(text: *const u8, length: usize);
    /// Shows the server's page of the address, which no page of the program is at.
    safe fn leave();
    /// Goes to the address once the code that runs has ended, in place of this one in the browser's history if it
    /// `replaces`.
    safe fn navigate(text: *const u8, length: usize, replaces: bool);
    /// Sends the request, which [`sharp_answer`] answers under its number.
    safe fn request(number: u32, text: *const u8, length: usize);
    /// Writes what the event that is handled now holds under a name where [`sharp_reserve`] says, and gives how long it
    /// is: a field of the event, or after `target.`, of the element it happened to. `prevent` keeps the browser from what
    /// it does on the event.
    safe fn event(name: *const u8, length: usize) -> usize;
    /// Gives the fields of an address that fits a pattern, as JSON, or nothing. The text is the pattern and the address,
    /// each a line.
    safe fn route(text: *const u8, length: usize) -> usize;
    /// Gives the address of a pattern and its fields as JSON, each a line.
    safe fn written(text: *const u8, length: usize) -> usize;
    /// The number the event holds under a name.
    safe fn event_number(name: *const u8, length: usize) -> f64;
}

/// The function a closure of no parameters runs, which gives what it threw.
type Run = unsafe extern "C" fn(ManuallyDrop<Reference>) -> Option<Reference>;

/// Where a closure's table holds its function, past the entries of every object.
const FUNCTION: usize = 7;

/// An `Async` object, as compiled code lays it out.
#[repr(C)]
struct Async {
    holders: i64,
    table: *const u8,
    frame: *mut Frame,
    ran: u8,
    thrown: Option<Reference>,
}

/// The start of a coroutine's frame, as LLVM lays it out: the function that goes on, which is null at its end.
#[repr(C)]
struct Frame {
    resume: Option<unsafe extern "C" fn(*mut Self)>,
}

/// A request of the page, until the code that sent it read the answer.
struct Request {
    answer: Option<Text>,
}

thread_local! {
    /// What draws the page.
    static DRAW: RefCell<Option<Reference>> = const { RefCell::new(None) };
    /// The page that is shown, which the app's routes opened.
    static PAGE: RefCell<Option<Reference>> = const { RefCell::new(None) };
    static TASKS: RefCell<Vec<Reference>> = const { RefCell::new(Vec::new()) };
    static REQUESTS: RefCell<Vec<Option<Request>>> = const { RefCell::new(Vec::new()) };
    /// What the browser writes before a call, or as an answer.
    static RESERVED: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// What the server's page waited for, a line for each `@await`, and the lines that were taken.
    static SAVED: RefCell<(Vec<u8>, usize)> = const { RefCell::new((Vec::new(), 0)) };
    /// The path and the query of the page's address.
    static ADDRESS: RefCell<Option<Text>> = const { RefCell::new(None) };
    /// No handler of an outer element sees the event.
    static STOPPED: Cell<bool> = const { Cell::new(false) };
    /// The program runs now, and draws the page once it is done.
    static BUSY: Cell<bool> = const { Cell::new(false) };
    /// The soonest time a waiting call asked for.
    static SOONEST: Cell<f64> = const { Cell::new(f64::INFINITY) };
}

/// Where the object is.
fn address(object: &Reference) -> *const Async {
    object.object().cast()
}

fn report(thrown: &Reference) {
    // SAFETY: compiled code throws exception objects alone.
    let text = unsafe { describe(thrown) };
    fail(text.as_ptr(), text.len());
}

/// Calls the closure, and reports what it throws.
fn call(closure: &Reference) {
    let object = address(closure);
    // SAFETY: every object starts with its count and its table.
    let table = unsafe { (*object).table }.cast::<Run>();
    // SAFETY: a closure's table holds its function there.
    let run = unsafe { table.add(FUNCTION).read() };
    // SAFETY: the closure takes nothing but itself, which this holds.
    if let Some(thrown) = unsafe { run(ManuallyDrop::new(closure.clone())) } {
        report(&thrown);
    }
}

/// Goes on with the call, and gives whether it ended.
fn step(task: &Reference) -> bool {
    let object = address(task).cast_mut();
    // SAFETY: an `Async` object is laid out so, and no compiled code runs now.
    let frame = unsafe { (*object).frame };
    // SAFETY: the object holds its frame until it is freed.
    if let Some(resume) = unsafe { (*frame).resume } {
        // SAFETY: as above.
        unsafe { resume(frame) };
    }
    // SAFETY: as above.
    if unsafe { (*frame).resume }.is_some() {
        return false;
    }
    // SAFETY: as above.
    if let Some(thrown) = unsafe { (*object).thrown.take() } {
        report(&thrown);
    }

    true
}

fn draw(adopting: bool) {
    let closure = DRAW.with_borrow(Clone::clone);
    let Some(closure) = closure else {
        return;
    };
    page::begin(adopting);
    call(&closure);
    if !page::end() {
        // The server's page is another than this program draws, so the program draws its own.
        page::clear();
        page::begin(false);
        call(&closure);
        page::end();
    }
    page::hand_on(call);
}

/// Goes on with every call that waits, then draws the page.
fn turn() {
    BUSY.set(true);
    SOONEST.set(f64::INFINITY);
    let tasks = TASKS.take();
    let waiting: Vec<Reference> = tasks.into_iter().filter(|task| !step(task)).collect();
    // A call may have started others.
    TASKS.with_borrow_mut(|tasks| tasks.splice(0..0, waiting).for_each(drop));
    draw(false);
    BUSY.set(false);
    sleep();
}

/// What the browser wrote.
pub(super) fn reserved() -> Text {
    Text::new(RESERVED.take())
}

/// Runs what a package calls, and draws the page where it may have changed. A package may call while the program runs,
/// which then draws soon.
pub(super) fn called_back(closure: &Reference, turns: bool) {
    call(closure);
    if !turns {
        return;
    }
    if BUSY.get() {
        SOONEST.set(0.0);
    } else {
        turn();
    }
}

fn sleep() {
    let soonest = SOONEST.get();
    if soonest.is_finite() {
        wake_in((soonest - now()).max(0.0));
    }
}

/// Shows what `draw` draws. `adopting` says the server sent the page with it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_show(closure: ManuallyDrop<Reference>, adopting: bool) {
    DRAW.set(Some(Reference::clone(&closure)));
    BUSY.set(true);
    draw(adopting);
    BUSY.set(false);
    sleep();
}

/// Takes what the browser wrote as what the server's page waited for.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_saved() {
    SAVED.set((RESERVED.take(), 0));
}

/// What the next `@await` of the server's page waited for, or nothing once the page is the program's.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_saved() -> Option<Text> {
    if !page::adopts() {
        return None;
    }

    SAVED.with_borrow_mut(|(lines, at)| {
        let rest = lines.get(*at..).filter(|rest| !rest.is_empty())?;
        let length = rest.iter().position(|byte| *byte == b'\n').unwrap_or(rest.len());
        let line = Text::new(rest[..length].to_vec());
        *at += length + 1;

        Some(line)
    })
}

/// Goes to the address the browser wrote.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_go() {
    ADDRESS.set(Some(Text::new(RESERVED.take())));
    turn();
}

/// What a route's struct holds, by the names of its fields.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_fields(route: ManuallyDrop<Reference>) -> Keyed {
    fields_of(&route)
}

/// The page that is shown.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_page() -> Option<Reference> {
    PAGE.with_borrow(Clone::clone)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_keep_page(page: ManuallyDrop<Option<Reference>>) {
    drop(PAGE.replace(Option::<Reference>::clone(&page)));
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_address() -> Text {
    ADDRESS.with_borrow(Clone::clone).unwrap_or_else(|| Text::new(Vec::new()))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_route(text: ManuallyDrop<Text>) -> Text {
    route(text.as_ptr(), text.len());

    Text::new(RESERVED.take())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_written(text: ManuallyDrop<Text>) -> Text {
    written(text.as_ptr(), text.len());

    Text::new(RESERVED.take())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_leave() {
    leave();
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_navigate(address: ManuallyDrop<Text>, replaces: bool) {
    navigate(address.as_ptr(), address.len(), replaces);
}

/// Forgets the page, since the browser shows one of the server's.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_left() {
    page::forget();
}

/// The function as an object, which [`sharp_page_run`] calls. The markup written in a component's tag is drawn where the
/// component shows it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_keep(closure: ManuallyDrop<Reference>) -> Reference {
    Reference::clone(&closure)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_run(closure: ManuallyDrop<Reference>) {
    call(&closure);
}

/// Starts the call, which goes on by itself.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_start(task: ManuallyDrop<Reference>) {
    let task = Reference::clone(&task);
    let object = address(&task).cast_mut();
    // SAFETY: as in `step`.
    unsafe { (*object).ran = 1 };
    if !step(&task) {
        TASKS.with_borrow_mut(|tasks| tasks.push(task));
    }
}

/// Room for `length` bytes, which the browser writes before its next call.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_reserve(length: usize) -> *mut u8 {
    RESERVED.with_borrow_mut(|reserved| {
        reserved.clear();
        reserved.resize(length, 0);

        reserved.as_mut_ptr()
    })
}

/// Runs the handlers of an event: the browser wrote the number of its name, and the number of each element with a
/// handler it reached, from the innermost out.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_event() {
    let named = RESERVED.take();
    let word = |bytes: &[u8]| bytes.iter().rev().fold(0, |word, &byte| (word << 8) | u32::from(byte));
    let mut words = named.chunks_exact(4).map(word);
    let name = words.next().unwrap_or(0);
    // A handler may take the element of the next out of the page.
    let handlers = page::handlers(words, name, || {
        draw(false);
    });
    STOPPED.set(false);
    BUSY.set(true);
    for handler in handlers {
        if STOPPED.get() {
            break;
        }
        call(&handler);
    }
    turn();
}

/// Keeps the event from the handlers of outer elements.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_stop() {
    STOPPED.set(true);
}

/// Goes on with what waited for a time.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_wake() {
    turn();
}

/// What the event that is handled now holds under the name.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_event(name: ManuallyDrop<Text>) -> Text {
    event(name.as_ptr(), name.len());

    Text::new(RESERVED.take())
}

/// The number the event that is handled now holds under the name.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_event_number(name: ManuallyDrop<Text>) -> f64 {
    event_number(name.as_ptr(), name.len())
}

/// Sends a request, and gives its number.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_start(text: ManuallyDrop<Text>) -> i64 {
    let number = requested();
    request(number as u32, text.as_ptr(), text.len());

    number as i64
}

/// The number of a new request.
pub(super) fn requested() -> usize {
    REQUESTS.with_borrow_mut(|requests| {
        let free = requests.iter().position(Option::is_none).unwrap_or(requests.len());
        if free == requests.len() {
            requests.push(None);
        }
        requests[free] = Some(Request { answer: None });

        free
    })
}

/// Whether the request was answered.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_over(number: i64) -> i64 {
    REQUESTS.with_borrow(|requests| {
        i64::from(matches!(requests.get(number as usize), Some(Some(Request { answer: Some(_) }))))
    })
}

/// The answer, after which the number is another request's.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_answer(number: i64) -> Text {
    let held = REQUESTS.with_borrow_mut(|requests| requests.get_mut(number as usize).and_then(Option::take));

    held.and_then(|held| held.answer).unwrap_or_else(|| Text::new(Vec::new()))
}

/// Answers the request with what the browser wrote.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_answer(number: u32) {
    let answer = Text::new(RESERVED.take());
    REQUESTS.with_borrow_mut(|requests| {
        if let Some(Some(held)) = requests.get_mut(number as usize) {
            held.answer = Some(answer);
        }
    });
    turn();
}

/// The time `nanoseconds` from now.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_wait_until(nanoseconds: i64) -> i64 {
    crate::clock::hrtime().saturating_add(nanoseconds)
}

/// Whether the time has come, and otherwise keeps it, for the page to wake by it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_wait_over(time: i64) -> bool {
    let over = crate::clock::hrtime() >= time;
    if !over {
        SOONEST.set(SOONEST.get().min(time as f64 / 1e6));
    }

    over
}

/// Code outside every `async` method waits for nothing in a browser, whose page would stand still.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_wait() {
    crate::console::end("InvalidOperationException: only an `async` method waits in the browser");
}

/// Why `Async.parallelAtMost` can't run `at_once` calls together, or nothing where it can.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_at_once_refusal(at_once: i64) -> Text {
    let why = if at_once < 1 {
        ["Async.parallelAtMost: atOnce is ", itoa::Buffer::new().format(at_once), ", and it must be 1 or more"].concat()
    } else {
        String::new()
    };

    Text::new(why.into_bytes())
}

/// The clock of the page.
pub mod clock {
    pub(crate) fn hrtime() -> i64 {
        (super::now() * 1e6) as i64
    }
}
