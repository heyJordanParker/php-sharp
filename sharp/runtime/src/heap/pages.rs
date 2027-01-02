//! Whole pages of memory, for what is too large for a list of pieces and too small for a mapping of its own.
//!
//! A region holds runs of pages one after another, and a table at its start says how long each run is. A run that is
//! given back joins the free ones beside it, as dlmalloc's pieces do, so memory that grows mostly finds the pages after
//! it free and stays where it is.
//!
//! The kernel takes a while to clear a page, so free pages that were written to are kept for the next run. The kernel
//! gets them back before the program would hold more than it ever did, and, as tcmalloc's caches do it, those that no
//! run needed for a while.

use std::cell::Cell;
use std::ptr::null_mut;
use std::ptr::without_provenance_mut;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use super::MOST;
use super::lock::Lock;
use super::map_plain;
use super::signed;
use super::unmap;
use super::unwritten;
use super::written;

pub(super) const PAGE: usize = 4096;

/// A region starts at a multiple of its size, so the address of a page says where its region starts.
const REGION: usize = 32 * 1024 * 1024;

const PAGES: usize = REGION / PAGE;

/// The pages of the table.
const TABLE: usize = (PAGES * size_of::<Run>()).div_ceil(PAGE);

/// How many pages are given back before the kernel gets those that no run needed in the meantime.
const WHILE: usize = 4096;

/// How much more than the program ever held it may hold for the pages it keeps, so few of them come and go.
const SLACK: isize = 256 * 1024;

/// The longest run of which a thread keeps one for itself.
const OWN: usize = 8;

/// What the table says of the run that starts at a page. The entry of its last page says how long it is, too.
#[repr(C)]
struct Run {
    next: *mut Run,
    before: *mut Run,
    pages: u32,
    /// How many pages from its first on may hold anything, where the run is free. The others are all zeros.
    written: u32,
}

/// What a run in use has in place of how many of its pages were written to.
const USED: u32 = u32::MAX;

/// The free runs, those of 2^n pages and more in the n-th list.
pub(super) struct Free {
    lists: [*mut Run; LISTS],
    /// The pages given back in this while, and the fewest that were free and written to in it.
    given: usize,
    fewest: usize,
}

/// How many free pages may hold anything, so that the program has their memory.
static WRITTEN: AtomicUsize = AtomicUsize::new(0);

const LISTS: usize = PAGES.ilog2() as usize + 1;

// SAFETY: the runs are the program's, and only who holds the lock reads or writes the table.
unsafe impl Send for Free {}

pub(super) static FREE: Lock<Free> = Lock::new(Free { lists: [null_mut(); LISTS], given: 0, fewest: 0 });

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
    unsafe fn add(&mut self, run: *mut Run, pages: usize, written: usize) {
        WRITTEN.fetch_add(written, Ordering::Relaxed);
        let first = &mut self.lists[Self::list_of(pages)];
        let held = Run { next: *first, before: null_mut(), pages: pages as u32, written: written as u32 };
        // SAFETY: each entry is of the region's table, and the lock is held.
        unsafe {
            let last = run.add(pages - 1);
            (*last).pages = pages as u32;
            (*last).written = written as u32;
            run.write(held);
            if let Some(first) = first.as_mut() {
                first.before = run;
            }
        }
        *first = run;
    }

    /// Takes the run out of its list, and gives how many pages it has and how many were written to.
    ///
    /// # Safety
    ///
    /// The run is a free one.
    unsafe fn remove(&mut self, run: *mut Run) -> (usize, usize) {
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
            let written = (*run).written as usize;
            let left = WRITTEN.fetch_sub(written, Ordering::Relaxed) - written;
            self.fewest = self.fewest.min(left);

            (pages, written)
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
                (*end).written = USED;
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
            let (all, written) = self.remove(found);
            if all > pages {
                self.add(found.add(pages), all - pages, written.saturating_sub(pages));
            }
            Self::hold(found, pages);
            self.keep_within(pages.saturating_sub(written));

            Some((start_of(found), written == 0))
        }
    }

    /// Gives free pages to the kernel where the program would hold more than ever with `more` pages.
    fn keep_within(&self, more: usize) {
        if more > 0 && is_beyond(more * PAGE) {
            self.give_to_kernel(usize::MAX);
        }
    }

    /// Has the kernel take the memory of `most` free pages back, or of a few more.
    fn give_to_kernel(&self, most: usize) {
        let mut left = most;
        for first in self.lists.iter().rev() {
            let mut run = *first;
            // SAFETY: a list holds entries of free runs, and the lock is held.
            while let Some(free) = unsafe { run.as_mut() } {
                if left == 0 {
                    return;
                }
                let written = free.written as usize;
                // SAFETY: the pages are free, so nothing reads what they hold.
                if written > 0 && unsafe { give_to_kernel(start_of(run), written * PAGE) } {
                    WRITTEN.fetch_sub(written, Ordering::Relaxed);
                    left = left.saturating_sub(written);
                    // SAFETY: the last page's entry is of the same table.
                    unsafe { (*run.add(free.pages as usize - 1)).written = 0 };
                    free.written = 0;
                }
                run = free.next;
            }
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
            self.add(first, PAGES - TABLE, 0);
        }

        Some(first)
    }

    /// Takes back a run that was in use.
    ///
    /// # Safety
    ///
    /// Nothing reads or writes the pages after this.
    unsafe fn give(&mut self, start: usize, pages: usize) {
        let (mut run, mut all, mut written) = (entry_of(start), pages, pages);
        // SAFETY: the entries before and after the run are of the same table: the table's own is in use, and a run that
        // ends its region has none after it.
        unsafe {
            let before = run.sub(1);
            if (*before).written != USED {
                run = run.sub((*before).pages as usize);
                let before = self.remove(run).0;
                all += before;
                written += before;
            }
            let after = start + pages * PAGE;
            if !after.is_multiple_of(REGION) && (*entry_of(after)).written != USED {
                let (after, of) = self.remove(entry_of(after));
                if of > 0 {
                    written = all + of;
                }
                all += after;
            }
            self.add(run, all, written);
        }
        self.given += pages;
        if self.given > WHILE {
            self.give_to_kernel(self.fewest);
            self.given = 0;
            self.fewest = WRITTEN.load(Ordering::Relaxed);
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
            if (*next).written == USED || ((*next).pages as usize) < more {
                return false;
            }
            let (all, written) = self.remove(next);
            if all > more {
                self.add(next.add(more), all - more, written.saturating_sub(more));
            }
            Self::hold(entry_of(start), wanted);
            self.keep_within(more.saturating_sub(written));
        }

        true
    }
}

/// Says how many of the last bytes of the run in use may never have been written to, and gives how many it said before.
fn expect_unwritten(start: usize, bytes: usize) -> usize {
    // SAFETY: the entry is of the region's table, and only who has the run reads or writes this part of it.
    unsafe { std::mem::replace(&mut (*entry_of(start)).next, without_provenance_mut(bytes)).addr() }
}

/// Whether the program would hold more than it ever did with `more` bytes and the free pages it keeps.
fn is_beyond(more: usize) -> bool {
    let kept = WRITTEN.load(Ordering::Relaxed) * PAGE;
    let most = MOST.load(Ordering::Relaxed);

    kept > 0 && written().saturating_add(signed(kept + more)) > most + most / 32 + SLACK
}

/// Has the kernel take the memory of the free pages back where the program would hold more than it ever did with
/// `more` bytes.
pub(super) fn keep_within(more: usize) {
    if is_beyond(more) {
        free(|free| free.give_to_kernel(usize::MAX));
    }
}

/// The bytes of the kernel's own pages, which are 16 KiB on a Mac with Apple silicon, and may be more than [`PAGE`] on
/// other computers too.
fn kernel_page() -> usize {
    static KNOWN: AtomicUsize = AtomicUsize::new(0);

    let known = KNOWN.load(Ordering::Relaxed);
    if known != 0 {
        return known;
    }
    // SAFETY: `sysconf` reads a setting of the system.
    let size = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(PAGE).max(PAGE);
    KNOWN.store(size, Ordering::Relaxed);

    size
}

/// The start and the size of the kernel's pages that the memory covers whole.
const fn whole_pages(start: usize, size: usize, page: usize) -> (usize, usize) {
    let first = start.next_multiple_of(page);

    (first, ((start + size) / page * page).saturating_sub(first))
}

/// Has the kernel take the memory of free pages back, and says whether they are zeros then.
///
/// The kernel takes its own pages alone, and rounds what it is asked for up to them. So it is asked for those the
/// memory covers whole, as what stands beside it in the first and the last may be in use.
///
/// # Safety
///
/// Nothing reads what the pages hold.
pub(super) unsafe fn give_to_kernel(start: usize, size: usize) -> bool {
    let (first, whole) = whole_pages(start, size, kernel_page());
    if whole == 0 {
        return false;
    }
    let zeros = cfg!(target_os = "linux");
    let advice = if zeros { libc::MADV_DONTNEED } else { libc::MADV_FREE };
    // SAFETY: the caller's contract above.
    let done = unsafe { libc::madvise(first as *mut libc::c_void, whole, advice) } == 0;

    done && zeros && whole == size
}

fn free<T>(with: impl FnOnce(&mut Free) -> T) -> T {
    with(&mut FREE.lock())
}

/// A run of so many pages, or null, and whether it is all zeros.
pub(super) fn take(pages: usize) -> (*mut u8, bool) {
    if pages <= OWN {
        let own = HELD.with(|held| held[pages].take());
        if own != 0 {
            expect_unwritten(own, 0);
            return (own as *mut u8, false);
        }
    }

    free(|free| free.take(pages)).map_or((null_mut(), false), |(start, zeros)| {
        expect_unwritten(start, 0);
        (start as *mut u8, zeros)
    })
}

/// Takes back a run of so many pages.
///
/// # Safety
///
/// [`take`] gave it, and nothing reads or writes it after this.
pub(super) unsafe fn give(start: *mut u8, pages: usize) {
    let mut gone = start.addr();
    unwritten(expect_unwritten(gone, 0), 0);
    if pages <= OWN {
        gone = HELD.with(|held| held[pages].replace(gone));
        if gone == 0 {
            return;
        }
    }
    // SAFETY: the caller's contract above.
    free(|free| unsafe { free.give(gone, pages) });
}

/// Says that memory of `old` bytes grew into the run of `new` ones, whose last bytes nothing wrote to yet.
pub(super) fn grew(start: *mut u8, old: usize, new: usize) {
    unwritten(expect_unwritten(start.addr(), new - old), new - old);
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
        let before = expect_unwritten(place, 0);
        let after = before.saturating_sub((pages - wanted) * PAGE);
        expect_unwritten(place, after);
        unwritten(before, after);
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
    unwritten(expect_unwritten(place, 0), 0);
    expect_unwritten(moved, 0);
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
    use super::whole_pages;

    #[test]
    fn the_kernel_gets_only_its_own_pages_that_are_free_whole() {
        let page = 16 * 1024;
        let base = 64 * page;

        assert_eq!(whole_pages(base, 3 * page, page), (base, 3 * page));
        assert_eq!(whole_pages(base + PAGE, 3 * page, page), (base + page, 2 * page));
        assert_eq!(whole_pages(base, page + PAGE, page), (base, page));
        assert_eq!(whole_pages(base + PAGE, page, page).1, 0);
        assert_eq!(whole_pages(base + PAGE, PAGE, PAGE), (base + PAGE, PAGE));
    }

    /// A free `PAGE` at the start of a kernel page whose other bytes are in use: the kernel page keeps what it holds, as
    /// the kernel rounds what it is asked for up to the whole page. On macOS the page stays resident after `MADV_FREE`
    /// until memory runs short, so the test reads the bit of `mincore` that the advice clears at once, which says the
    /// page was written since it was last given back.
    #[test]
    fn a_free_page_beside_memory_in_use_leaves_the_kernel_page_as_it_is() {
        // SAFETY: `sysconf` reads a setting of the system.
        let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(PAGE).max(PAGE);
        // SAFETY: an anonymous mapping of its own, which nothing else reads.
        let mapped = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                2 * page,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            )
        };
        assert_ne!(mapped, libc::MAP_FAILED);
        let start = (mapped as usize).next_multiple_of(page);
        // SAFETY: the kernel page at `start` lies within the mapping.
        unsafe { std::ptr::write_bytes(start as *mut u8, 0xAB, page) };

        // SAFETY: the test reads the rest of the page after this call, and the first `PAGE` not at all.
        unsafe { super::give_to_kernel(start, PAGE) };

        // SAFETY: as above.
        let beside = unsafe { std::slice::from_raw_parts((start + PAGE) as *const u8, page - PAGE) };
        assert!(beside.iter().all(|byte| *byte == 0xAB));
        if page > PAGE {
            // The page was written, so the system says so until the advice takes the page.
            let mut resident = [0u8; 1];
            // SAFETY: the page is mapped, and `resident` holds the one byte a page of the range needs.
            let asked = unsafe { libc::mincore(start as *mut libc::c_void, page, resident.as_mut_ptr().cast()) };
            let written = if cfg!(target_os = "macos") { 4 } else { 1 };
            assert_eq!((asked, resident[0] & written), (0, written));
        }
        // SAFETY: the mapping made above, which nothing holds any more.
        unsafe { libc::munmap(mapped, 2 * page) };
    }

    #[test]
    fn runs_keep_what_is_written_and_never_overlap() {
        let mut state = 88_172_645_463_325_252u64;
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
        for round in 0..4000u32 {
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
