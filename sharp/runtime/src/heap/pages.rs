//! Whole pages of memory, for what is too large for a list of pieces and too small for a mapping of its own.
//!
//! A region holds runs of pages one after another, and a table at its start says how long each run is. A run that is
//! given back joins the free ones beside it, as dlmalloc's pieces do, so memory that grows mostly finds the pages after
//! it free and stays where it is.

use std::cell::Cell;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::PoisonError;

use super::map_plain;
use super::unmap;

pub(super) const PAGE: usize = 4096;

/// A region starts at a multiple of its size, so the address of a page says where its region starts.
const REGION: usize = 32 * 1024 * 1024;

const PAGES: usize = REGION / PAGE;

/// The pages of the table.
const TABLE: usize = (PAGES * size_of::<Run>()).div_ceil(PAGE);

/// How many pages are given back before the kernel gets the run they are in.
const KEPT: usize = 256;

/// The longest run of which a thread keeps one for itself.
const OWN: usize = 8;

/// What the table says of the run that starts at a page. The entry of its last page says how long it is, too.
#[repr(C)]
struct Run {
    next: *mut Run,
    before: *mut Run,
    pages: u32,
    state: State,
}

/// What the pages of a run hold.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum State {
    Used,
    /// The run is free, and all zeros.
    Zeros,
    /// The run is free, and some of its pages were written to.
    Written,
}

/// The free runs, those of 2^n pages and more in the n-th list.
struct Free {
    lists: [*mut Run; LISTS],
    /// The pages given back since the last were given to the kernel.
    kept: usize,
}

const LISTS: usize = PAGES.ilog2() as usize + 1;

// SAFETY: the runs are the program's, and only who holds the lock reads or writes the table.
unsafe impl Send for Free {}

static FREE: Mutex<Free> = Mutex::new(Free { lists: [null_mut(); LISTS], kept: 0 });

thread_local! {
    /// One free run of each length up to [`OWN`] pages, which no other thread sees.
    static HELD: [Cell<usize>; OWN + 1] = const { [const { Cell::new(0) }; OWN + 1] };
}

/// The first page of the run whose entry it is.
fn start_of(run: *mut Run) -> usize {
    let region = run.addr() & !(REGION - 1);

    region + (run.addr() - region) / size_of::<Run>() * PAGE
}

/// The entry of the page at the address.
fn entry_of(page: usize) -> *mut Run {
    let region = page & !(REGION - 1);

    (region as *mut Run).wrapping_add((page - region) / PAGE)
}

/// How many pages the bytes take.
pub(super) const fn pages_for(size: usize) -> usize {
    size.div_ceil(PAGE)
}

impl Free {
    fn list_of(pages: usize) -> usize {
        pages.ilog2() as usize
    }

    /// Writes a free run into the table and its list.
    ///
    /// # Safety
    ///
    /// The pages are nobody's.
    unsafe fn add(&mut self, run: *mut Run, pages: usize, state: State) {
        let first = &mut self.lists[Self::list_of(pages)];
        let held = Run { next: *first, before: null_mut(), pages: pages as u32, state };
        // SAFETY: each entry is of the region's table, and the lock is held.
        unsafe {
            let last = run.add(pages - 1);
            (*last).pages = pages as u32;
            (*last).state = state;
            run.write(held);
            if let Some(first) = first.as_mut() {
                first.before = run;
            }
        }
        *first = run;
    }

    /// Takes the run out of its list, and gives how many pages it has and what they hold.
    ///
    /// # Safety
    ///
    /// The run is a free one.
    unsafe fn remove(&mut self, run: *mut Run) -> (usize, State) {
        // SAFETY: the caller's contract above, and the lock is held.
        unsafe {
            let (next, before, pages) = ((*run).next, (*run).before, (*run).pages as usize);
            match before.as_mut() {
                Some(before) => before.next = next,
                None => self.lists[Self::list_of(pages)] = next,
            }
            if let Some(next) = next.as_mut() {
                next.before = before;
            }

            (pages, (*run).state)
        }
    }

    /// Marks the pages from the run's first on as in use.
    ///
    /// # Safety
    ///
    /// The pages are in no list.
    unsafe fn hold(run: *mut Run, pages: usize) {
        // SAFETY: as in `add`.
        unsafe {
            for end in [run, run.add(pages - 1)] {
                (*end).pages = pages as u32;
                (*end).state = State::Used;
            }
        }
    }

    fn take(&mut self, pages: usize) -> Option<(usize, bool)> {
        let own = Self::list_of(pages);
        let mut found = self.lists[own];
        // SAFETY: a list holds entries of free runs.
        while let Some(run) = unsafe { found.as_ref() }
            && (run.pages as usize) < pages
        {
            found = run.next;
        }
        if found.is_null() {
            found = self.lists[own + 1..].iter().copied().find(|first| !first.is_null()).or_else(|| self.region())?;
        }
        // SAFETY: the run is free and long enough, and what is left of it is nobody's.
        unsafe {
            let (all, state) = self.remove(found);
            if all > pages {
                self.add(found.add(pages), all - pages, state);
            }
            Self::hold(found, pages);

            Some((start_of(found), state == State::Zeros))
        }
    }

    /// Maps a region, whose pages are one free run.
    fn region(&mut self) -> Option<*mut Run> {
        let mapped = map_plain(REGION * 2)?.as_ptr().addr();
        let start = mapped.next_multiple_of(REGION);
        unmap(mapped, start - mapped);
        unmap(start + REGION, mapped + REGION - start);
        let first = entry_of(start + TABLE * PAGE);
        // SAFETY: the region is new, and its table is in use for as long as the program runs.
        unsafe {
            Self::hold(start as *mut Run, TABLE);
            self.add(first, PAGES - TABLE, State::Zeros);
        }

        Some(first)
    }

    /// Takes back a run that was in use.
    ///
    /// # Safety
    ///
    /// Nothing reads or writes the pages after this.
    unsafe fn give(&mut self, start: usize, pages: usize) {
        let (mut run, mut all) = (entry_of(start), pages);
        self.kept += pages;
        // SAFETY: the entries before and after the run are of the same table: the table's own is in use, and a run that
        // ends its region has none after it.
        unsafe {
            let before = run.sub(1);
            if (*before).state != State::Used {
                run = run.sub((*before).pages as usize);
                all += self.remove(run).0;
            }
            let after = start + pages * PAGE;
            if !after.is_multiple_of(REGION) && (*entry_of(after)).state != State::Used {
                all += self.remove(entry_of(after)).0;
            }
            let mut state = State::Written;
            if self.kept > KEPT {
                self.kept = 0;
                state = give_to_kernel(start_of(run), all * PAGE);
            }
            self.add(run, all, state);
        }
    }

    /// Gives the run in use the pages after it, where they are free.
    ///
    /// # Safety
    ///
    /// The run has `pages` pages, fewer than `wanted`.
    unsafe fn grow(&mut self, start: usize, pages: usize, wanted: usize) -> bool {
        let after = start + pages * PAGE;
        if after.is_multiple_of(REGION) {
            return false;
        }
        let next = entry_of(after);
        let more = wanted - pages;
        // SAFETY: the entry is of the same table, and a free run's says how long it is.
        unsafe {
            if (*next).state == State::Used || ((*next).pages as usize) < more {
                return false;
            }
            let (all, state) = self.remove(next);
            if all > more {
                self.add(next.add(more), all - more, state);
            }
            Self::hold(entry_of(start), wanted);
        }

        true
    }
}

/// Has the kernel take the memory of free pages back, and says what they hold then.
///
/// # Safety
///
/// Nothing reads what the pages hold.
pub(super) unsafe fn give_to_kernel(start: usize, size: usize) -> State {
    let zeros = cfg!(target_os = "linux");
    let advice = if zeros { libc::MADV_DONTNEED } else { libc::MADV_FREE };
    // SAFETY: the caller's contract above.
    let done = unsafe { libc::madvise(start as *mut libc::c_void, size, advice) } == 0;

    if done && zeros { State::Zeros } else { State::Written }
}

fn free<T>(with: impl FnOnce(&mut Free) -> T) -> T {
    with(&mut FREE.lock().unwrap_or_else(PoisonError::into_inner))
}

/// A run of so many pages, or null, and whether it is all zeros.
pub(super) fn take(pages: usize) -> (*mut u8, bool) {
    if pages <= OWN {
        let own = HELD.with(|held| held[pages].take());
        if own != 0 {
            return (own as *mut u8, false);
        }
    }

    free(|free| free.take(pages)).map_or((null_mut(), false), |(start, zeros)| (start as *mut u8, zeros))
}

/// Takes back a run of so many pages.
///
/// # Safety
///
/// [`take`] gave it, and nothing reads or writes it after this.
pub(super) unsafe fn give(start: *mut u8, pages: usize) {
    let mut gone = start.addr();
    if pages <= OWN {
        gone = HELD.with(|held| held[pages].replace(gone));
        if gone == 0 {
            return;
        }
    }
    // SAFETY: the caller's contract above.
    free(|free| unsafe { free.give(gone, pages) });
}

/// Changes how many pages the run has, and gives where it is then, or null.
///
/// # Safety
///
/// [`take`] gave it, and nothing reads or writes the old place after this where the new one is another.
pub(super) unsafe fn resize(start: *mut u8, pages: usize, wanted: usize) -> *mut u8 {
    if wanted == pages {
        return start;
    }
    let place = start.addr();
    if wanted < pages {
        // SAFETY: the caller gives up the pages past the ones it wants.
        free(|free| unsafe {
            Free::hold(entry_of(place), wanted);
            let rest = place + wanted * PAGE;
            Free::hold(entry_of(rest), pages - wanted);
            free.give(rest, pages - wanted);
        });
        return start;
    }
    // SAFETY: the caller's contract above.
    if free(|free| unsafe { free.grow(place, pages, wanted) }) {
        return start;
    }
    let Some((moved, _)) = free(|free| free.take(wanted)) else {
        return null_mut();
    };
    let moved = moved as *mut u8;
    // SAFETY: both hold the pages the run had, and are apart, and the caller gives up the old ones.
    unsafe {
        moved.copy_from_nonoverlapping(start, pages * PAGE);
        free(|free| free.give(place, pages));
    }

    moved
}

/// Gives the runs the thread keeps to all others, as it ends.
pub(super) fn leave() {
    HELD.with(|held| {
        for (pages, run) in held.iter().enumerate() {
            let run = run.take();
            if run != 0 {
                // SAFETY: a run a thread keeps is free.
                free(|free| unsafe { free.give(run, pages) });
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::PAGE;
    use super::give;
    use super::resize;
    use super::take;

    #[test]
    fn runs_keep_what_is_written_and_never_overlap() {
        let mut state = 88_172_645_463_325_252_u64;
        let mut next = |most: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;

            (state % most as u64) as usize
        };
        let mut held: Vec<(*mut u8, usize, u8)> = Vec::new();
        let fill = |start: *mut u8, pages: usize, byte: u8| {
            // SAFETY: the run is this test's own.
            unsafe { std::slice::from_raw_parts_mut(start, pages * PAGE) }.fill(byte);
        };
        let holds = |start: *mut u8, pages: usize, byte: u8| {
            // SAFETY: as above.
            unsafe { std::slice::from_raw_parts(start, pages * PAGE) }.iter().all(|&found| found == byte)
        };
        for round in 0..4000 {
            let byte = (round % 251) as u8 + 1;
            match next(3) {
                0 if !held.is_empty() => {
                    let (start, pages, byte) = held.swap_remove(next(held.len()));
                    assert!(holds(start, pages, byte), "a run given back holds what was written");
                    // SAFETY: the test reads the run no more.
                    unsafe { give(start, pages) };
                }
                1 if !held.is_empty() => {
                    let at = next(held.len());
                    let (start, pages, byte) = held[at];
                    let wanted = next(120) + 1;
                    // SAFETY: the test reads the run where it is then.
                    let moved = unsafe { resize(start, pages, wanted) };
                    assert!(holds(moved, pages.min(wanted), byte), "a run that grows keeps its bytes");
                    fill(moved, wanted, byte);
                    held[at] = (moved, wanted, byte);
                }
                _ => {
                    let pages = next(120) + 1;
                    let (start, zeros) = take(pages);
                    assert!(!zeros || holds(start, pages, 0), "a run that is all zeros is");
                    fill(start, pages, byte);
                    held.push((start, pages, byte));
                }
            }
        }
        for (start, pages, byte) in held {
            assert!(holds(start, pages, byte), "a run holds what was written to the end");
            // SAFETY: as above.
            unsafe { give(start, pages) };
        }
    }
}
