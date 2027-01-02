//! Frees objects that only hold each other, which their counts never do, by PHP's own algorithm: Bacon and Rajan's
//! synchronous cycle collection.
//!
//! Only an object whose table can visit what it holds takes part. One that lost a holder and has others left becomes a
//! root. Once there are as many roots as PHP collects at, the collector takes one holder away for each reference inside
//! what the roots reach. An object left with no holder is held by those references alone, so it is freed.
//!
//! A method with `yield` that is paused inside a `try` with a `finally` runs that block before it is freed, as PHP's
//! generator does. The collector gives the garbage its holders back, runs the blocks, and looks again, so what a block
//! stored somewhere live stays. What is still paused when the program or the request ends runs its blocks then.

use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::AtomicI64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use hashbrown::HashMap;
use hashbrown::HashSet;

use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::parallel;
use crate::value;
use crate::value::Header;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Table;
use crate::value::Text;

/// PHP's `GC_THRESHOLD_DEFAULT`, `GC_THRESHOLD_STEP`, `GC_THRESHOLD_MAX` and `GC_THRESHOLD_TRIGGER`. PHP counts from
/// its buffer's second place, so it collects at one root fewer than the threshold.
const THRESHOLD_LEAST: usize = 10_001;
const THRESHOLD_STEP: usize = 10_000;
const THRESHOLD_MOST: usize = 1_000_000_000;
const TOO_FEW: i64 = 100;

/// A count no program releases down to zero.
const HELD_FOR_GOOD: i64 = 1 << 62;

/// What a visit calls on each slot that holds a counted object or null.
pub type Each = unsafe extern "C" fn(slot: *mut *mut Header, context: *mut c_void);

/// Runs the `finally` blocks of the paused body `object` holds, and releases what the body keeps.
pub type Close = unsafe extern "C" fn(object: NonNull<Header>);

/// Calls `each` on each slot of `object` that holds a counted object or null.
pub type Visit = unsafe extern "C" fn(object: NonNull<Header>, each: Each, context: *mut c_void);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Color {
    Black,
    Gray,
    White,
}

thread_local! {
    static ROOTS: RefCell<HashSet<NonNull<Header>>> = RefCell::new(HashSet::new());
    static COLLECTING: Cell<bool> = const { Cell::new(false) };
    static THRESHOLD: Cell<usize> = const { Cell::new(THRESHOLD_LEAST) };
    static DISABLED: Cell<bool> = const { Cell::new(false) };
    static RUNS: Cell<i64> = const { Cell::new(0) };
    static COLLECTED: Cell<i64> = const { Cell::new(0) };
    static SPENT: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    static PAUSED: RefCell<Paused> = const { RefCell::new(Paused { last: Vec::new(), before: None }) };
    static PAUSES: Cell<u64> = const { Cell::new(0) };
    /// What a `finally` threw as a body was closed, until the program's next statement throws it on.
    static PENDING: Cell<Option<Reference>> = const { Cell::new(None) };
    static STARTED: Instant = Instant::now();
    static STATUS_KEYS: [Text; 12] = [
        "running",
        "protected",
        "full",
        "runs",
        "collected",
        "threshold",
        "buffer_size",
        "roots",
        "application_time",
        "collector_time",
        "destructor_time",
        "free_time",
    ]
    .map(|name| Text::new(name.as_bytes().to_vec()));
}

/// How many threads hold something in [`PENDING`], which compiled code reads after each statement that can close a body.
#[unsafe(export_name = "sharp_pending")]
pub static SHARP_PENDING: AtomicI64 = AtomicI64::new(0);

/// A body paused inside a `try` with a `finally`, when it paused, and what closes it.
type PausedBody = (NonNull<Header>, u64, Close);

/// The paused bodies whose release runs a `finally`.
struct Paused {
    /// Those that paused last, in their order. A body that reads another one pauses after it and goes on before it, so
    /// the one that goes on is nearly always the last.
    last: Vec<PausedBody>,
    /// Those from before, so no number of them makes one long to find.
    before: Option<HashMap<NonNull<Header>, (u64, Close)>>,
}

impl Paused {
    /// How many [`Self::last`] holds.
    const LAST: usize = 16;

    fn insert(&mut self, object: NonNull<Header>, order: u64, close: Close) {
        if self.last.len() == Self::LAST {
            let past = self.last.drain(..Self::LAST / 2).map(|(object, order, close)| (object, (order, close)));
            self.before.get_or_insert_default().extend(past);
        }
        self.last.push((object, order, close));
    }

    #[inline]
    fn remove(&mut self, object: NonNull<Header>) -> Option<Close> {
        if let Some((_, _, close)) = self.last.pop_if(|(held, _, _)| *held == object) {
            return Some(close);
        }

        self.remove_earlier(object)
    }

    fn remove_earlier(&mut self, object: NonNull<Header>) -> Option<Close> {
        if let Some(at) = self.last.iter().rposition(|(held, _, _)| *held == object) {
            return Some(self.last.remove(at).2);
        }

        self.before.as_mut()?.remove(&object).map(|(_, close)| close)
    }

    fn get(&self, object: NonNull<Header>) -> Option<Close> {
        let last = self.last.iter().find(|(held, _, _)| *held == object).map(|(_, _, close)| *close);

        last.or_else(|| self.before.as_ref()?.get(&object).map(|(_, close)| *close))
    }

    /// The one that paused before every other one.
    fn first(&self) -> Option<NonNull<Header>> {
        let before = self.before.iter().flatten().min_by_key(|(_, (order, _))| *order).map(|(object, _)| *object);

        before.or_else(|| self.last.first().map(|(object, _, _)| *object))
    }
}

/// Keeps `object`, which lost a holder and has others left, to look at later.
///
/// # Safety
///
/// `object` is a live object whose table can visit what it holds.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_cycle_root(object: NonNull<Header>) {
    // SAFETY: the caller's contract above.
    let header = unsafe { object.as_ref() };
    // Most objects that lose a holder lose another one before a collection runs.
    if header.buffered() || header.app() || header.lasts() {
        return;
    }
    // A thread that ends lets go of its arrays after its roots are gone.
    let Ok(roots) = ROOTS.try_with(|roots| {
        let mut roots = roots.borrow_mut();
        roots.insert(object);
        header.buffer(true);
        // Other threads read the object while a `parallel()` runs, so it keeps its table then.
        if let Some(recorded) = value::recorded(header.table.get())
            && !parallel::running()
        {
            header.table.set(recorded);
        }
        roots.len()
    }) else {
        return;
    };
    let threshold = THRESHOLD.get();
    if roots >= threshold - 1 && !DISABLED.get() && !COLLECTING.get() && !parallel::running() {
        // PHP's `gc_adjust_threshold`: runs that free little come further apart.
        let next = if gc_collect_cycles() < TOO_FEW {
            (threshold + THRESHOLD_STEP).min(THRESHOLD_MOST)
        } else {
            threshold.saturating_sub(THRESHOLD_STEP).max(THRESHOLD_LEAST)
        };
        THRESHOLD.set(next);
    }
}

/// PHP's `gc_collect_cycles`: how many objects it freed.
pub fn gc_collect_cycles() -> i64 {
    if COLLECTING.get() || parallel::running() || ROOTS.with_borrow(HashSet::is_empty) {
        return 0;
    }
    COLLECTING.set(true);
    let started = Instant::now();
    // What has code to run first is kept for another pass, so passes go on until one frees.
    let freed = loop {
        // SAFETY: each root is live, since an object that dies is forgotten.
        if let Some(freed) = unsafe { collect(&ROOTS.take(), true) } {
            break freed as i64;
        }
    };
    COLLECTING.set(false);
    SPENT.set(SPENT.get() + started.elapsed());
    RUNS.set(RUNS.get() + 1);
    COLLECTED.set(COLLECTED.get() + freed);

    freed
}

/// PHP's `gc_enable`.
pub fn gc_enable() {
    DISABLED.set(false);
}

/// PHP's `gc_disable`, after which only `gc_collect_cycles` collects.
pub fn gc_disable() {
    DISABLED.set(true);
}

/// PHP's `gc_enabled`.
#[must_use]
pub fn gc_enabled() -> bool {
    !DISABLED.get()
}

/// PHP's `gc_status`.
#[must_use]
pub fn gc_status() -> Array {
    let seconds = |spent: Duration| Mixed::Float(spent.as_secs_f64());
    let values = [
        Mixed::Bool(COLLECTING.get()),
        Mixed::Bool(false),
        Mixed::Bool(false),
        Mixed::Int(RUNS.get()),
        Mixed::Int(COLLECTED.get()),
        Mixed::Int(THRESHOLD.get() as i64),
        Mixed::Int(16 * 1024),
        Mixed::Int(ROOTS.with_borrow(HashSet::len) as i64),
        seconds(STARTED.with(Instant::elapsed)),
        seconds(SPENT.get()),
        seconds(Duration::ZERO),
        seconds(Duration::ZERO),
    ];
    let mut status = Array::new();
    STATUS_KEYS.with(|keys| {
        for (key, value) in keys.iter().zip(values) {
            status.insert(Key::Text(key.clone()), value);
        }
    });

    status
}

/// Takes what this thread keeps to look at later, for the thread that waits on it.
pub(crate) fn take_roots() -> Vec<usize> {
    ROOTS.take().into_iter().map(|object| object.as_ptr().expose_provenance()).collect()
}

/// Keeps what `take_roots` took from another thread.
pub(crate) fn keep_roots(roots: Vec<usize>) {
    let roots = roots.into_iter().filter_map(|object| NonNull::new(std::ptr::with_exposed_provenance_mut(object)));
    ROOTS.with_borrow_mut(|kept| kept.extend(roots));
}

/// Marks `object` and what it holds as app state, which the threads of an app share.
///
/// # Safety
///
/// `object` is a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_app_publish(object: NonNull<Header>) {
    unsafe extern "C" fn each(slot: *mut *mut Header, context: *mut c_void) {
        // SAFETY: the visit gives a slot of its object.
        if let Some(child) = NonNull::new(unsafe { slot.read() }) {
            // SAFETY: `context` is the list `sharp_app_publish` passes.
            unsafe { &mut *context.cast::<Vec<NonNull<Header>>>() }.push(child);
        }
    }

    let mut pending = vec![object];
    while let Some(object) = pending.pop() {
        // SAFETY: the caller's contract, and a slot's object is live while the slot holds it.
        let header = unsafe { object.as_ref() };
        // What this thread listed it forgets first, which gives the object the table that visits it again.
        if header.buffered() {
            // SAFETY: as above.
            unsafe { sharp_cycle_forget(object) };
            header.buffer(false);
        }
        if let Some(seen) = value::unrecorded(header.table.get()) {
            header.table.set(seen);
        }
        if header.share()
            && let Some(visit) = header.table.get().visit
        {
            // SAFETY: the table is the object's own.
            unsafe { visit(object, each, std::ptr::from_mut(&mut pending).cast()) };
        }
    }
}

/// As [`sharp_app_publish`], for what was written into `holder`: it is app state where `holder` is, or where `holder` is
/// null, which stands for a class's statics.
///
/// # Safety
///
/// `holder` and `written` are each null or a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_app_written(holder: *const Header, written: *mut Header) {
    // SAFETY: the caller's contract above.
    if unsafe { holder.as_ref() }.is_none_or(Header::app)
        && let Some(written) = NonNull::new(written)
    {
        // SAFETY: as above.
        unsafe { sharp_app_publish(written) };
    }
}

/// Forgets `object`, which is about to be freed.
///
/// # Safety
///
/// `object` is not freed yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_cycle_forget(object: NonNull<Header>) {
    // SAFETY: the caller's contract above. Every root has its bit set, so one without it is no root.
    if !unsafe { object.as_ref() }.buffered() {
        return;
    }
    // As above: with the roots gone, there is nothing to forget.
    let _ = ROOTS.try_with(|roots| roots.borrow_mut().remove(&object));
}

/// Keeps `object`, a body paused inside a `try` with a `finally`, and what closes it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_paused(object: NonNull<Header>, close: Close) {
    let order = PAUSES.get();
    PAUSES.set(order + 1);
    let _ = PAUSED.try_with(|paused| paused.borrow_mut().insert(object, order, close));
}

/// Forgets `object`, whose body goes on or is being closed.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_resumed(object: NonNull<Header>) {
    let _ = PAUSED.try_with(|paused| paused.borrow_mut().remove(object));
}

/// Keeps what a `finally` threw as its body was closed. The first one is thrown on, and the rest are released.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_pending_throw(exception: Reference) {
    let held = PENDING.take();
    if held.is_none() {
        SHARP_PENDING.fetch_add(1, Ordering::Relaxed);
    }
    PENDING.set(held.or(Some(exception)));
}

/// What to throw on, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_pending_take() -> Option<Reference> {
    let held = PENDING.take();
    if held.is_some() {
        SHARP_PENDING.fetch_sub(1, Ordering::Relaxed);
    }

    held
}

/// Closes what is still paused, in the order each paused, as the program or the request ends.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_paused_end() {
    while let Some(object) = PAUSED.with_borrow(Paused::first) {
        let Some(close) = PAUSED.with_borrow_mut(|paused| paused.remove(object)) else {
            break;
        };
        // SAFETY: a paused body is live, since it is forgotten as it is closed.
        let held = unsafe { Reference::hold(object) };
        // SAFETY: `close` is the object's own.
        unsafe { close(object) };
        drop(held);
    }
}

/// Frees what the roots reach and nothing else holds, and gives how many. Where one of those is a waiting generator
/// with an open `finally`, it runs that code with every holder given back, frees nothing, and gives `None`.
///
/// When `closes`, garbage that has a `finally` to run is closed and looked at again, and otherwise it stays.
///
/// # Safety
///
/// Each of `roots` is a live object whose table can visit what it holds.
unsafe fn collect(roots: &HashSet<NonNull<Header>>, closes: bool) -> Option<usize> {
    let mut colors: HashMap<NonNull<Header>, Color> = HashMap::new();
    let mut pending: Vec<NonNull<Header>> = Vec::new();
    for &root in roots {
        // SAFETY: each root is live.
        let header = unsafe { root.as_ref() };
        header.buffer(false);
        if header.app() {
            continue;
        }
        if let Some(seen) = value::unrecorded(header.table.get()) {
            header.table.set(seen);
        }
        if colors.insert(root, Color::Gray).is_none() {
            pending.push(root);
        }
    }
    while let Some(object) = pending.pop() {
        // SAFETY: a root, or an object a live one holds.
        for (_, child) in unsafe { children(object) } {
            // SAFETY: as above.
            unsafe { add_holders(child, -1) };
            if colors.insert(child, Color::Gray).is_none() {
                pending.push(child);
            }
        }
    }

    pending.extend(roots.iter().filter(|root| colors.contains_key(*root)));
    while let Some(object) = pending.pop() {
        if colors.get(&object) != Some(&Color::Gray) {
            continue;
        }
        // SAFETY: no object is freed yet.
        if unsafe { object.as_ref() }.holders() > 0 {
            // SAFETY: as above.
            unsafe { hold_again(object, &mut colors) };
        } else {
            colors.insert(object, Color::White);
            // SAFETY: as above.
            pending.extend(unsafe { children(object) }.into_iter().map(|(_, child)| child));
        }
    }

    let white = |colors: &HashMap<NonNull<Header>, Color>| -> Vec<NonNull<Header>> {
        colors.iter().filter(|(_, color)| **color == Color::White).map(|(object, _)| *object).collect()
    };
    let mut garbage = white(&colors);
    // SAFETY: no object is freed yet.
    let mut generators: Vec<_> = garbage.iter().filter_map(|&object| unsafe { value::closing(object) }).collect();
    // PHP runs them in the order it numbered them.
    generators.sort_by_key(Reference::number);
    if !generators.is_empty() {
        for &object in &garbage {
            // SAFETY: as above.
            for (_, child) in unsafe { children(object) } {
                // SAFETY: as above.
                unsafe { add_holders(child, 1) };
            }
        }
        for &object in &garbage {
            // SAFETY: as above, and it has a visit, or it would not be here.
            unsafe { sharp_cycle_root(object) };
        }
        generators.iter().for_each(Reference::close);

        return None;
    }
    let closing: Vec<(NonNull<Header>, Close)> = PAUSED.with_borrow(|paused| {
        garbage.iter().filter_map(|object| paused.get(*object).map(|close| (*object, close))).collect()
    });
    if !closing.is_empty() {
        // The blocks read the garbage, so each object takes its holders back, or only what they reach when this run
        // closes nothing.
        let kept = if closes { garbage.clone() } else { closing.iter().map(|(object, _)| *object).collect() };
        for object in kept {
            if colors.get(&object) == Some(&Color::White) {
                // SAFETY: no object is freed yet.
                unsafe { hold_again(object, &mut colors) };
            }
        }
        if !closes {
            // SAFETY: no object is freed yet.
            unsafe { keep(closing.iter().map(|(object, _)| *object)) };
            garbage = white(&colors);
        } else {
            // SAFETY: no object is freed yet.
            unsafe { keep(garbage.iter().copied()) };
            // SAFETY: each is live, and held here until every block ran.
            let held: Vec<_> = closing.iter().map(|(object, _)| unsafe { Reference::hold(*object) }).collect();
            for (object, close) in closing {
                sharp_resumed(object);
                // SAFETY: `close` is the object's own.
                unsafe { close(object) };
            }
            drop(held);
            // SAFETY: what was freed since is forgotten.
            unsafe { collect(&ROOTS.take(), false) };
            // A closed body often lets its cycle go by counting alone, so what was found is what the run freed, which
            // decides when the next run is.
            return Some(garbage.len());
        }
    }
    // Freeing an object releases what it holds. What takes part in a cycle already lost that holder, so its slot takes
    // an object that stands for nothing.
    for &object in &garbage {
        // SAFETY: no object is freed yet.
        for (slot, _) in unsafe { children(object) } {
            // SAFETY: the slot is one of the object's, which only the collector reads now.
            unsafe { slot.write(std::ptr::from_ref(&NOTHING.0).cast_mut()) };
        }
    }
    // SAFETY: no object is freed yet.
    let freed = garbage.iter().filter(|&&object| unsafe { value::counted_as_freed(object) }).count();
    for object in garbage {
        // SAFETY: the object is live until its own table frees it, and no live object holds it.
        let free = unsafe { object.as_ref() }.table.get().free;
        // SAFETY: as above.
        unsafe { free(object) };
    }

    Some(freed)
}

/// The object a slot of freed garbage takes. A shared variable outside the garbage may keep the slot past the run.
struct Nothing(Header);

// SAFETY: no thread writes it: its count never ends, so none is counted, and its table visits nothing, so none records
// it as a root.
unsafe impl Sync for Nothing {}

static NOTHING: Nothing = Nothing(Header { holders: AtomicI64::new(HELD_FOR_GOOD), table: Cell::new(&Table::NOTHING) });

/// Keeps each of `objects` as a root for a later run.
///
/// # Safety
///
/// Each of `objects` is live.
unsafe fn keep(objects: impl Iterator<Item = NonNull<Header>>) {
    ROOTS.with_borrow_mut(|roots| {
        for object in objects {
            // SAFETY: the caller's contract above.
            unsafe { object.as_ref() }.buffer(true);
            roots.insert(object);
        }
    });
}

/// Gives `object` and what it reaches their holders back, since something outside holds it.
///
/// # Safety
///
/// `object` and each object it reaches is live.
unsafe fn hold_again(object: NonNull<Header>, colors: &mut HashMap<NonNull<Header>, Color>) {
    colors.insert(object, Color::Black);
    let mut pending = vec![object];
    while let Some(object) = pending.pop() {
        // SAFETY: the caller's contract above.
        for (_, child) in unsafe { children(object) } {
            // SAFETY: as above.
            unsafe { add_holders(child, 1) };
            if colors.insert(child, Color::Black) != Some(Color::Black) {
                pending.push(child);
            }
        }
    }
}

/// # Safety
///
/// `object` is live.
unsafe fn add_holders(object: NonNull<Header>, holders: i64) {
    // SAFETY: the caller's contract above.
    let held = unsafe { &object.as_ref().holders };
    held.fetch_add(holders, Ordering::Relaxed);
}

/// Each slot of `object` that holds an object which takes part, and that object.
///
/// # Safety
///
/// `object` is live, and its table can visit what it holds.
unsafe fn children(object: NonNull<Header>) -> Vec<(*mut *mut Header, NonNull<Header>)> {
    unsafe extern "C" fn keep(slot: *mut *mut Header, context: *mut c_void) {
        // SAFETY: the visit gives a slot of its object.
        let Some(child) = NonNull::new(unsafe { slot.read() }) else {
            return;
        };
        // SAFETY: a slot's object is live while the slot holds it.
        let header = unsafe { child.as_ref() };
        // Another thread may hold app state and change it now, so no collection looks at it. What is never freed holds
        // constants alone.
        if header.table.get().visit.is_some() && !header.lasts() && !header.app() {
            // SAFETY: `context` is the list `children` passes.
            unsafe { &mut *context.cast::<Vec<(*mut *mut Header, NonNull<Header>)>>() }.push((slot, child));
        }
    }

    let mut found = Vec::new();
    // SAFETY: the caller's contract above.
    if let Some(visit) = unsafe { object.as_ref() }.table.get().visit {
        // SAFETY: the table is the object's own.
        unsafe { visit(object, keep, std::ptr::from_mut(&mut found).cast()) };
    }

    found
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::ptr::NonNull;
    use std::rc::Rc;

    use super::Each;
    use super::Visit;
    use super::gc_collect_cycles;
    use crate::mixed::Array;
    use crate::mixed::Mixed;
    use crate::value;
    use crate::value::Body;
    use crate::value::Header;
    use crate::value::Kept;
    use crate::value::Key;
    use crate::value::Reference;
    use crate::value::Text;

    thread_local! {
        static LIVE: Cell<i64> = const { Cell::new(0) };
        static CLOSED: Cell<i64> = const { Cell::new(0) };
    }

    struct Parent {
        children: Array,
    }

    impl Body for Parent {
        const VISIT: Option<Visit> = Some(visit_parent);
    }

    impl Drop for Parent {
        fn drop(&mut self) {
            LIVE.set(LIVE.get() - 1);
        }
    }

    unsafe extern "C" fn visit_parent(object: NonNull<Header>, each: Each, context: *mut c_void) {
        // SAFETY: only a `Parent` has this visit in its table.
        let parent = unsafe { value::body_of::<Parent>(object) };
        // SAFETY: an `Array` is one pointer.
        unsafe { each(std::ptr::from_mut(&mut parent.children).cast(), context) };
    }

    /// An object whose array holds it, as a parent that lists its children is held by each of them.
    fn cycle(listed: bool) {
        LIVE.set(LIVE.get() + 1);
        let parent = Reference::new(Parent { children: Array::new() });
        let mut children = Array::new();
        if listed {
            children.push(Mixed::Object(parent.clone()));
        } else {
            let mut nested = Array::new();
            nested.push(Mixed::Object(parent.clone()));
            children.insert(Key::Text(Text::new(b"child".to_vec())), Mixed::Array(nested));
        }
        // SAFETY: the object is a `Parent`, which nothing reads now.
        let object = unsafe { NonNull::new_unchecked(parent.object().cast_mut().cast()) };
        // SAFETY: as above.
        let held = unsafe { value::body_of::<Parent>(object) };
        held.children = children;
        drop(parent);
    }

    const CYCLES: u32 = 100_000;

    fn recorded_after(array: &Array) -> usize {
        drop(array.clone());
        drop(array.clone());
        super::ROOTS.with_borrow(hashbrown::HashSet::len)
    }

    #[test]
    fn only_an_array_that_held_an_object_is_recorded_and_once() {
        let object = || Mixed::Object(Reference::new(Parent { children: Array::new() }));
        let mut list = Array::list([Mixed::Int(1), Mixed::Int(2)]);
        let mut table = Array::new();
        table.insert(Key::Text(Text::new(b"name".to_vec())), Mixed::text(b"value"));
        assert_eq!((recorded_after(&list), recorded_after(&table)), (0, 0));

        list.push(Mixed::Array(Array::list([Mixed::Int(3)])));
        table.insert(Key::Text(Text::new(b"children".to_vec())), Mixed::Array(Array::new()));
        assert_eq!((recorded_after(&list), recorded_after(&table)), (0, 0));

        list.push(Mixed::Array(Array::list([object()])));
        table.insert(Key::Text(Text::new(b"children".to_vec())), object());
        assert_eq!(recorded_after(&list), 1);
        // The array, and the table that holds its entries.
        let mut written = table.clone();
        written.insert(Key::Word(0), Mixed::Int(1));
        assert_eq!(recorded_after(&table), 3);
        assert_eq!(recorded_after(&written), 4);
        assert_eq!(gc_collect_cycles(), 0);
        assert_eq!(recorded_after(&list), 1);
    }

    struct Open {
        held: Rc<RefCell<Mixed>>,
        open: bool,
    }

    impl Kept for Open {
        fn values(&mut self, seen: &mut dyn FnMut(&mut Mixed)) {
            seen(&mut self.held.borrow_mut());
        }

        fn closes(&self) -> bool {
            self.open
        }

        fn close(&mut self) {
            assert!(matches!(&*self.held.borrow(), Mixed::Object(held) if held.holders() == 2), "its values are whole");
            self.open = false;
            CLOSED.set(CLOSED.get() + 1);
        }
    }

    #[test]
    fn a_cycle_runs_what_it_has_to_close_before_it_is_freed() {
        let held = Rc::new(RefCell::new(Mixed::Null));
        let object = Reference::keeping(0, Box::new(Open { held: Rc::clone(&held), open: true }));
        *held.borrow_mut() = Mixed::Object(object.clone());
        drop(object);

        assert_eq!((gc_collect_cycles(), CLOSED.get()), (1, 1));
    }

    #[test]
    fn a_cycle_let_go_after_a_collection_kept_it_is_freed() {
        LIVE.set(1);
        let parent = Reference::new(Parent { children: Array::new() });
        // SAFETY: the object is a `Parent`, which nothing reads now.
        let object = unsafe { NonNull::new_unchecked(parent.object().cast_mut().cast()) };
        // SAFETY: as above.
        unsafe { value::body_of::<Parent>(object) }.children.push(Mixed::Object(parent.clone()));
        drop(parent.clone());
        assert_eq!((gc_collect_cycles(), parent.holders()), (0, 2));
        drop(parent);
        // The object and the array that holds it.
        assert_eq!((gc_collect_cycles(), LIVE.get()), (2, 0));
    }

    #[test]
    fn what_app_state_holds_is_freed_by_a_thread_without_being_listed_by_another() {
        let held = Reference::new(Parent { children: Array::new() });
        let other = std::mem::ManuallyDrop::new(held.clone()).object_pointer().as_ptr().expose_provenance();
        // SAFETY: the object is live.
        unsafe { super::sharp_app_publish(held.object_pointer()) };
        // Loses a holder here, with another left.
        drop(held);
        let freed = std::thread::spawn(move || {
            if let Some(other) = NonNull::new(std::ptr::with_exposed_provenance_mut(other)) {
                // SAFETY: `other` is the holder the clone above made.
                drop(unsafe { Reference::unheld(other) });
            }
        });
        assert!(freed.join().is_ok(), "the other thread frees it");

        assert_eq!(super::ROOTS.with_borrow(hashbrown::HashSet::len), 0, "a freed object is listed");
    }

    #[test]
    fn cycles_through_arrays_are_freed_as_they_are_made() {
        let mut most = 0;
        for at in 0..CYCLES {
            cycle(at % 2 == 0);
            most = most.max(LIVE.get());
        }
        gc_collect_cycles();
        assert_eq!(LIVE.get(), 0);
        assert!(most <= 20_000, "{most} objects were live at once");
    }
}
