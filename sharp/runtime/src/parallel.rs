//! `List.parallel()`: a list's items, run on every core. The threads read what the caller holds where it is, so while
//! they run, each counts holders atomically and none collects cycles.

use std::cell::Cell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::NonNull;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicPtr;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use crate::cycles;
use crate::names::Words;
use crate::throw::sharp_raise;
use crate::throw::sharp_thrown;
use crate::throw::throwing;
use crate::value::Header;
use crate::value::List;
use crate::value::Reference;
use crate::value::handles_here;

/// How long the caller runs items itself before it starts threads, which a short list never pays for.
const ALONE: Duration = Duration::from_millis(1);

const STACK: usize = 16 << 20;

thread_local! {
    /// The list of object numbers the threads of a run share, which is the caller's, or null outside a run.
    static NUMBERS: Cell<*mut c_void> = const { Cell::new(std::ptr::null_mut()) };
}

/// The function a run calls, which its threads call at once.
struct Run<'run>(&'run dyn Fn(usize));

// SAFETY: `each`'s caller says the function can be called on several threads at once.
unsafe impl Sync for Run<'_> {}

/// Whether this thread shares objects with others now.
pub(crate) fn running() -> bool {
    !NUMBERS.get().is_null()
}

/// [`running`], for what a name calls to pick the copy that counts atomically.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_parallel_running() -> bool {
    running()
}

/// The list this thread takes object numbers from while it shares objects, or none while it takes them from its own.
pub(crate) fn numbers() -> Option<*mut c_void> {
    Some(NUMBERS.get()).filter(|list| !list.is_null())
}

/// Gives the `List` of what `run` gives for `context` and each index below `count`, run on every core.
///
/// The `List` is in the indexes' order. A call that throws raises its exception with `sharp_raise` and gives null, and
/// then the run gives null and leaves the first index's exception for `sharp_thrown`.
///
/// # Safety
///
/// `run` can be called with `context` on several threads at once, and no call changes what another reads. Each call
/// gives the holder of a counted object, or null when it throws.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_parallel(
    count: usize,
    run: unsafe extern "C" fn(*const c_void, usize) -> *mut Header,
    context: *const c_void,
) -> Option<List<Reference>> {
    let context = context.expose_provenance();
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let parts: Vec<AtomicPtr<Header>> = std::iter::repeat_with(AtomicPtr::default).take(count).collect();
    let item = |index: usize| {
        // SAFETY: the caller's contract above.
        let given = unsafe { run(std::ptr::with_exposed_provenance(context), index) };
        parts[index].store(given, Ordering::Release);
    };
    // SAFETY: the caller's contract above.
    unsafe { each(count, cores, ALONE, &item) };
    let given: Vec<Reference> = parts
        .into_iter()
        .filter_map(|part| NonNull::new(part.into_inner()))
        // SAFETY: the call gave the holder, which nothing else takes.
        .map(|part| unsafe { Reference::given(part) })
        .collect();

    (!throwing()).then(|| List::new(given))
}

/// The list that a run's threads write their answers into, each at the places of its own items.
macro_rules! answers {
    ($($room:ident $place:ident $element:ty,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $room(count: i64) -> List<$element> {
            List::new(vec![<$element>::default(); usize::try_from(count).unwrap_or_default()])
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $place(answers: ManuallyDrop<List<$element>>, at: i64, part: ManuallyDrop<List<$element>>) -> i64 {
            answers.place(usize::try_from(at).unwrap_or(usize::MAX), &part);

            at
        }
    )* };
}

answers! {
    sharp_parallel_room_words sharp_parallel_place_words i64,
    sharp_parallel_room_bytes sharp_parallel_place_bytes bool,
}

/// Calls `run` with each index below `count`, on up to `threads` threads, once the caller alone ran for `alone`.
///
/// # Safety
///
/// `run` can be called on several threads at once, and no call changes what another reads. What the calls share is
/// what compiled code holds, which counts its holders atomically while `running` says so.
///
/// # Panics
///
/// When `run` panics.
pub unsafe fn each(count: usize, threads: usize, alone: Duration, run: &dyn Fn(usize)) {
    let started = Instant::now();
    let mut taken = 0;
    // A thread of a run starts none of its own.
    while taken < count && (running() || threads < 2 || started.elapsed() < alone) {
        run(taken);
        taken += 1;
        if throwing() {
            return;
        }
    }
    if taken == count {
        return;
    }

    let run = Run(run);
    let numbers = handles_here().expose_provenance();
    let next = AtomicUsize::new(taken);
    let first: Mutex<Option<(usize, usize)>> = Mutex::new(None);
    let work = || {
        // The whole of it, which threads can share, rather than its function alone.
        let run = &run;
        NUMBERS.set(std::ptr::with_exposed_provenance_mut(numbers));
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            if index >= count {
                break;
            }
            (run.0)(index);
            if !throwing() {
                continue;
            }
            // No item after this one can be the first, and each one before it was taken already.
            next.fetch_max(count, Ordering::Relaxed);
            let thrown = sharp_thrown().expose_provenance();
            let mut first = first.lock().unwrap_or_else(PoisonError::into_inner);
            if first.is_some_and(|(earlier, _)| earlier < index) {
                release(thrown);
            } else if let Some((_, later)) = first.replace((index, thrown)) {
                release(later);
            }
        }
    };

    // The caller counts atomically before the first thread reads what it holds.
    NUMBERS.set(std::ptr::with_exposed_provenance_mut(numbers));
    let roots = std::thread::scope(|scope| {
        let spawn = |_| {
            let worker = std::thread::Builder::new().stack_size(STACK);
            let worker = worker.spawn_scoped(scope, || {
                work();
                NUMBERS.set(std::ptr::null_mut());

                cycles::take_roots()
            });

            worker.ok()
        };
        #[expect(clippy::needless_collect, reason = "every thread starts before the caller takes its first item")]
        let workers: Vec<_> = (1..threads.min(count - taken)).filter_map(spawn).collect();
        work();

        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    });
    NUMBERS.set(std::ptr::null_mut());
    cycles::keep_roots(roots);

    if let Some((_, thrown)) = first.into_inner().unwrap_or_else(PoisonError::into_inner) {
        sharp_raise(std::ptr::with_exposed_provenance(thrown));
    }
}

/// Lets go of an exception no code catches, since an earlier item threw one.
fn release(exception: usize) {
    // SAFETY: what was raised is a counted object, whose holder came with it.
    drop(unsafe { Words::object(std::ptr::with_exposed_provenance(exception)).take() });
}
