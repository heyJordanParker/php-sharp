//! The memory of a program: compiled code's objects and all that Rust allocates.
//!
//! Whoever frees memory says its size, so a small piece has no header, and freeing one looks nothing up. Each thread
//! keeps the free pieces of a size in a list of its own, as tcmalloc's thread caches do. A list that grows long goes to
//! the other threads as a whole. The pieces are cut from [`chunks`], which another size takes once all are free. Large memory is mapped by itself, so growing it moves no bytes, and what is between
//! takes whole [`pages`].

#![expect(clippy::multiple_unsafe_ops_per_block, reason = "the reads and writes of one piece are safe for one reason")]

use std::alloc::GlobalAlloc;
use std::alloc::Layout;
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::atomic::AtomicIsize;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

mod chunks;
mod lock;
mod pages;

use lock::Lock;

/// The largest piece the lists hold.
const LARGEST: usize = 16 * 1024;

/// The largest piece of which a thread takes several at first.
const SMALL: usize = 1024;

/// How many sizes there are: each 8 bytes up to 128, then 8 for each doubling up to 1,024, and 16 for each after it.
const SIZES: usize = 40 + 16 * 4;

/// The least a piece holds: what a free one keeps in it.
const LEAST: usize = size_of::<Free>();

/// The bytes a thread keeps free of one size before it hands them on.
const KEPT: usize = 256 * 1024;

/// How many pieces of each size those are.
static MOST_KEPT: [usize; SIZES] = {
    let mut most = [0; SIZES];
    let mut bin = 0;
    while bin < SIZES {
        most[bin] = KEPT / size_of_bin(bin);
        bin += 1;
    }

    most
};

/// From this size on, memory is mapped by itself.
const MAPPED: usize = 512 * 1024;

/// From this size on, a mapping asks for huge pages.
const HUGE: usize = 8 * 1024 * 1024;

/// A free piece.
#[repr(C)]
struct Free {
    next: *const Free,
    /// How many pieces its list holds from it on.
    count: usize,
}

// SAFETY: the one shared piece is `END`, which no thread writes.
unsafe impl Sync for Free {}

/// The end of each list, so an empty one is read as any other.
static END: Free = Free { next: null(), count: 0 };

/// A thread's pieces of one size.
struct Bin {
    free: Cell<*const Free>,
    /// The part of the last run that is not cut yet.
    uncut: Cell<*mut u8>,
    left: Cell<usize>,
    /// The bytes of the next run.
    run: Cell<usize>,
}

impl Bin {
    const fn new() -> Self {
        Self { free: Cell::new(&raw const END), uncut: Cell::new(null_mut()), left: Cell::new(0), run: Cell::new(0) }
    }
}

thread_local! {
    static BINS: [Bin; SIZES] = const { [const { Bin::new() }; SIZES] };

    /// Hands the thread's pieces on as it ends.
    static LEAVES: Leaves = const { Leaves };
}

struct Leaves;

impl Drop for Leaves {
    fn drop(&mut self) {
        BINS.with(|bins| {
            for (index, bin) in bins.iter().enumerate() {
                hand_on(bin, index);
            }
        });
        pages::leave();
    }
}

/// Lists that threads handed on, for each size.
static HANDED: [Lock<Handed>; SIZES] = [const { Lock::new(Handed(null())) }; SIZES];

/// The first piece of the last list handed on. The second piece of a list holds the list handed on before it in place
/// of its count, so handing one on takes no memory.
struct Handed(*const Free);

// SAFETY: a list that was handed on is no thread's until one takes it.
unsafe impl Send for Handed {}

/// Which list holds pieces for `size` bytes.
#[inline(always)]
const fn bin_of(size: usize) -> usize {
    let size = if size < LEAST { LEAST } else { size };
    match size {
        0..=128 => size.div_ceil(8) - 1,
        129..=256 => 16 + (size - 129) / 16,
        257..=512 => 24 + (size - 257) / 32,
        513..=1024 => 32 + (size - 513) / 64,
        // The highest bit of what is below the size says which doubling it is in, and the next four bits where in it.
        _ => {
            let top = (size - 1).ilog2() as usize;

            40 + (top - 10) * 16 + (((size - 1) >> (top - 4)) & 15)
        }
    }
}

/// The bytes of each piece of a list.
#[inline(always)]
const fn size_of_bin(bin: usize) -> usize {
    match bin {
        0..16 => (bin + 1) * 8,
        16..24 => 128 + (bin - 15) * 16,
        24..32 => 256 + (bin - 23) * 32,
        32..40 => 512 + (bin - 31) * 64,
        _ => {
            let (doubling, part) = ((bin - 40) / 16, (bin - 40) % 16);

            (16 + part + 1) << (doubling + 6)
        }
    }
}

/// Whether a piece of `size` bytes has room for `wanted`, and goes back to the same list with either size.
#[inline]
pub(crate) const fn has_room(size: usize, wanted: usize) -> bool {
    is_piece(wanted) && bin_of(size) == bin_of(wanted)
}

/// Whether a list holds pieces for `size` bytes. What nearly fills whole pages takes those, which join the free ones
/// beside them once they are given back, so a list that doubles takes the place of others.
#[inline(always)]
const fn is_piece(size: usize) -> bool {
    size <= pages::PAGE || size <= LARGEST && (size - 1) % pages::PAGE < pages::PAGE - LEAST_LEFT
}

/// The bytes that memory leaves of its last page at most, where it takes whole pages.
const LEAST_LEFT: usize = 512;

/// `size` bytes, at most [`LARGEST`], which hold anything. It gives no null: a program with no memory left ends.
#[inline(always)]
fn take(size: usize) -> *mut u8 {
    let index = bin_of(size);
    BINS.with(|bins| {
        let bin = &bins[index];
        let first = bin.free.get();
        // SAFETY: a list's piece is free, and `END` is never written.
        let next = unsafe { (*first).next };
        if next.is_null() {
            return cut(index);
        }
        bin.free.set(next);

        first.cast_mut().cast()
    })
}

/// Takes back what [`take`] gave for `size` bytes.
///
/// # Safety
///
/// Nothing reads or writes the piece after this.
#[inline(always)]
#[expect(clippy::cast_ptr_alignment, reason = "a piece starts at a multiple of 8")]
unsafe fn give(piece: *mut u8, size: usize) {
    let index = bin_of(size);
    BINS.with(|bins| {
        let bin = &bins[index];
        let next = bin.free.get();
        // SAFETY: as in `take`.
        let count = unsafe { (*next).count } + 1;
        let piece = piece.cast::<Free>();
        // SAFETY: a piece has room for a `Free`, and the caller gives it up.
        unsafe { piece.write(Free { next, count }) };
        bin.free.set(piece);
        if count >= MOST_KEPT[index] {
            hand_on(bin, index);
        }
    });
}

/// Hands the thread's free pieces of the size on.
#[cold]
#[inline(never)]
fn hand_on(bin: &Bin, index: usize) {
    let first = bin.free.get();
    // SAFETY: a list's piece is free, and `END` is never written.
    let second = unsafe { (*first).next };
    // One piece alone has no second to hold what came before it, so it stays in the list.
    if second.is_null() || std::ptr::eq(second, &raw const END) {
        return;
    }
    bin.free.set(&raw const END);
    let mut handed = HANDED[index].lock();
    // SAFETY: the pieces are free, and in this thread's list alone.
    unsafe {
        chunks::LISTED.fetch_add((*first).count * size_of_bin(index), Ordering::Relaxed);
        (*second.cast_mut()).count = handed.0 as usize;
    }
    handed.0 = first;
}

/// Takes a list some thread handed on, and gives its first piece.
fn take_handed(bin: &Bin, index: usize) -> Option<*mut u8> {
    let mut handed = HANDED[index].lock();
    let first = handed.0;
    if first.is_null() {
        return None;
    }
    // SAFETY: a list handed on has two pieces at least, which are no thread's.
    let (second, count) = unsafe { ((*first).next.cast_mut(), (*first).count) };
    // SAFETY: as above.
    unsafe {
        handed.0 = (*second).count as *const Free;
        (*second).count = count - 1;
    }
    chunks::LISTED.fetch_sub(count * size_of_bin(index), Ordering::Relaxed);
    bin.free.set(second);

    Some(first.cast_mut().cast())
}

/// A piece for a thread whose list is empty.
#[inline(never)]
fn cut(index: usize) -> *mut u8 {
    BINS.with(|bins| {
        let bin = &bins[index];
        let size = size_of_bin(index);
        if bin.left.get() < size {
            if let Some(piece) = take_handed(bin, index) {
                return piece;
            }
            // Registers what hands the pieces on. A thread past that has no later one, and its pieces stay unused.
            let _ = LEAVES.try_with(|_| ());
            // A size few objects have takes little, so a small program stays small.
            let least = if size > SMALL { size.next_multiple_of(16) } else { (size * 8).next_multiple_of(16) };
            let run = bin.run.get().clamp(least, chunks::CHUNK);
            bin.run.set(run * 2);
            let (start, left) = if run >= chunks::CHUNK / 8 {
                chunks::chunk_of(size)
            } else {
                // A run holds as many whole pieces as fit, so none of it stays unused.
                let run = (run / size * size).next_multiple_of(16);

                (chunks::run_of(run), run)
            };
            bin.uncut.set(start);
            bin.left.set(left);
        }
        let piece = bin.uncut.get();
        // SAFETY: the run has `size` bytes left.
        bin.uncut.set(unsafe { piece.add(size) });
        bin.left.set(bin.left.get() - size);

        piece
    })
}

/// The last large memory that was given back, up to [`SPARED`] bytes in all, which the next large memory takes. So a
/// program that makes a few large lists over and over has the kernel clear no memory for them. What the next one leaves
/// of it stays after it, so it grows into that. All of it goes before anything else is mapped, so a program never holds
/// more for it.
static SPARES: Lock<[Spare; 4]> = Lock::new([Spare::NONE; 4]);

/// How many bytes they have.
static SPARE: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy)]
struct Spare {
    start: usize,
    size: usize,
}

/// The largest memory that is spared.
const SPARED: usize = 64 * 1024 * 1024;

impl Spare {
    const NONE: Self = Self { start: 0, size: 0 };

    fn end(self) -> usize {
        self.start + self.size
    }

    /// Takes the first `size` bytes.
    fn take(&mut self, size: usize) -> usize {
        let start = self.start;
        self.start += size;
        self.size -= size;

        start
    }
}

fn spares<T>(with: impl FnOnce(&mut [Spare; 4]) -> T) -> T {
    let mut spares = SPARES.lock();
    let given = with(&mut spares);
    SPARE.store(spares.iter().map(|spare| spare.size).sum(), Ordering::Relaxed);

    given
}

/// Gives the spared memory back to the kernel where the program would hold more than it ever did with it and `more`
/// bytes, which come from elsewhere.
fn give_spares_beyond(more: usize) {
    let spare = SPARE.load(Ordering::Relaxed);
    if spare > 0 && written().saturating_add(signed(spare + more)) > MOST.load(Ordering::Relaxed) {
        give_spares();
    }
}

/// Memory of `size` bytes, a multiple of a mapping's, which hold anything.
fn mapped(size: usize) -> Option<NonNull<u8>> {
    let spared = spares(|spares| {
        let fits = |spare: &&mut Spare| spare.size >= size;
        // One that is hardly larger was given back by memory of the same size. Else the largest has most room to grow.
        let same = spares.iter().position(|spare| (size..=size + size / 8).contains(&spare.size));
        let spare = match same {
            Some(same) => Some(&mut spares[same]),
            None => spares.iter_mut().filter(fits).max_by_key(|spare| spare.size),
        };

        spare.map(|spare| spare.take(size))
    });
    if let Some(start) = spared {
        return NonNull::new(start as *mut u8);
    }
    give_spares();

    map(size)
}

/// Whether spared memory gave the mapping that ends at `end` its next `more` bytes.
#[cfg(target_os = "linux")]
fn grows_into_spare(end: usize, more: usize) -> bool {
    spares(|spares| {
        let after = spares.iter_mut().find(|spare| spare.start == end && spare.size >= more);

        after.map(|spare| spare.take(more)).is_some()
    })
}

/// Takes back what [`mapped`] gave for `size` bytes.
fn give_back(start: usize, size: usize) {
    let mut given = Spare { start, size };
    let gone = spares(|spares| {
        for spare in spares.iter_mut().filter(|spare| spare.size > 0) {
            if spare.start == given.end() || spare.end() == given.start {
                given = Spare { start: spare.start.min(given.start), size: spare.size + given.size };
                *spare = Spare::NONE;
            }
        }
        let held: usize = spares.iter().map(|spare| spare.size).sum();
        if held + given.size > SPARED {
            return std::mem::replace(spares, [given, Spare::NONE, Spare::NONE, Spare::NONE]);
        }
        let mut gone = [Spare::NONE; 4];
        if let Some(least) = spares.iter_mut().min_by_key(|spare| spare.size) {
            gone[0] = std::mem::replace(least, given);
        }

        gone
    });
    unmap_each(gone);
    if given.size > SPARED {
        give_spares();
    }
}

fn unmap_each(spares: [Spare; 4]) {
    for spare in spares {
        unmap(spare.start, spare.size);
    }
}

/// Gives the spared memory back to the kernel.
fn give_spares() {
    let gone = spares(|spares| std::mem::replace(spares, [Spare::NONE; 4]));
    unmap_each(gone);
}

/// Large memory whose bytes its last reader goes through once. The kernel has back what is read of it, where the program
/// would hold more than it ever did, so what is made from the bytes takes their place.
pub(crate) struct Passing {
    start: usize,
    end: usize,
    gone: usize,
}

impl Passing {
    /// How many bytes are read before the kernel gets them.
    const STEP: usize = 256 * 1024;

    /// # Safety
    ///
    /// Nothing reads the bytes after this one has passed them, and they are in memory of their own where there are as
    /// many as [`MAPPED`].
    pub(crate) unsafe fn new(bytes: &[u8]) -> Self {
        let start = bytes.as_ptr().addr().next_multiple_of(pages::PAGE);
        let end = if bytes.len() < MAPPED { start } else { bytes.as_ptr_range().end.addr() };

        Self { start, end, gone: 0 }
    }

    /// Says that the bytes before `next` are read.
    #[inline]
    pub(crate) fn pass(&mut self, next: *const u8) {
        if next.addr().min(self.end) >= self.start + Self::STEP {
            self.give(next.addr());
        }
    }

    #[cold]
    fn give(&mut self, next: usize) {
        let size = (next.min(self.end) - self.start) / pages::PAGE * pages::PAGE;
        if written() + signed(size) > MOST.load(Ordering::Relaxed) {
            // SAFETY: nothing reads the bytes any more, as whoever made this says.
            unsafe { pages::give_to_kernel(self.start, size) };
            HELD.fetch_sub(signed(size), Ordering::Relaxed);
            self.gone += size;
        }
        self.start += size;
    }
}

impl Drop for Passing {
    /// The memory counts as held until it is given back as a whole.
    fn drop(&mut self) {
        HELD.fetch_add(signed(self.gone), Ordering::Relaxed);
    }
}

fn unmap(start: usize, size: usize) {
    if size > 0 {
        // SAFETY: the caller gives up a mapping of its own, or a part of one.
        unsafe { libc::munmap(start as *mut c_void, size) };
    }
}

/// Maps an area. A small one takes no huge pages, as the last one it touches would stay almost empty.
fn area_of(size: usize) -> Option<NonNull<u8>> {
    give_spares();
    let area = map_plain(size)?;
    if size >= 4 * HUGE {
        widen(area.as_ptr(), size);
    }

    Some(area)
}

/// Maps `size` bytes of zeros.
fn map(size: usize) -> Option<NonNull<u8>> {
    let mapped = map_plain(size)?;
    widen(mapped.as_ptr(), size);

    Some(mapped)
}

fn map_plain(size: usize) -> Option<NonNull<u8>> {
    let access = libc::PROT_READ | libc::PROT_WRITE;
    // SAFETY: a new private mapping changes no other memory.
    let mapped = unsafe { libc::mmap(null_mut(), size, access, libc::MAP_PRIVATE | libc::MAP_ANON, -1, 0) };
    if std::ptr::eq(mapped, libc::MAP_FAILED) {
        return None;
    }

    NonNull::new(mapped.cast())
}

/// Asks for huge pages behind a large mapping, which take one fault for each 2 MiB.
fn widen(mapped: *mut u8, size: usize) {
    #[cfg(target_os = "linux")]
    if size >= HUGE {
        // SAFETY: the advice is about a mapping of the caller's, and changes none of its bytes. A kernel that has no huge
        // pages refuses it.
        unsafe { libc::madvise(mapped.cast(), size, libc::MADV_HUGEPAGE) };
    }
    let _ = (mapped, size);
}

/// The bytes a mapping for `size` takes.
const fn mapping(size: usize) -> usize {
    size.next_multiple_of(16 * 1024)
}

/// The bytes a thread holds back before it adds them to [`HELD`], which every thread writes.
const STEP: isize = 64 * 1024;

static HELD: AtomicIsize = AtomicIsize::new(0);

/// The most of them that were written to at any time.
static MOST: AtomicIsize = AtomicIsize::new(0);

/// The bytes that memory grew by last, which its holder may not have reached yet, so the kernel may have them.
static UNWRITTEN: AtomicIsize = AtomicIsize::new(0);

/// The mappings that grew last, by where they start, and how many bytes each grew by.
static GROWN: Lock<[(usize, usize); 8]> = Lock::new([(0, 0); 8]);

/// The bytes the program holds that were written to, or may be.
fn written() -> isize {
    HELD.load(Ordering::Relaxed) - UNWRITTEN.load(Ordering::Relaxed)
}

/// Counts `after` bytes that may not be written to in place of `before`.
fn unwritten(before: usize, after: usize) {
    if before != after {
        UNWRITTEN.fetch_add(signed(after) - signed(before), Ordering::Relaxed);
    }
}

/// Says that the mapping at `old` is at `start` now and grew by `more` bytes, or is gone where that is nothing.
fn mapping_grew(old: usize, start: usize, more: usize) {
    let mut grown = GROWN.lock();
    let known = grown.iter().position(|&(start, _)| start == old);
    let place = match known {
        None if more == 0 => return,
        None => grown.iter_mut().min_by_key(|(_, more)| *more),
        Some(known) => grown.get_mut(known),
    };
    if let Some(place) = place {
        unwritten(place.1, more);
        *place = if more == 0 { (0, 0) } else { (start, more) };
    }
}

/// Has every fork hold each of the heap's locks, so the copy, which has the forking thread alone, finds none held by a
/// thread it doesn't have. The copy asks for memory before it starts its program.
pub(crate) fn hold_over_forks() {
    // SAFETY: the handlers take and let go of the heap's locks, and do nothing else.
    unsafe { libc::pthread_atfork(Some(hold_locks), Some(release_locks), Some(release_locks)) };
}

/// Takes the heap's locks, a lock before each one that is taken while it is held.
extern "C" fn hold_locks() {
    for handed in &HANDED {
        handed.hold();
    }
    chunks::AREA.hold();
    chunks::EMPTY.hold();
    SPARES.hold();
    GROWN.hold();
    pages::FREE.hold();
}

extern "C" fn release_locks() {
    for handed in &HANDED {
        handed.release();
    }
    chunks::AREA.release();
    chunks::EMPTY.release();
    SPARES.release();
    GROWN.release();
    pages::FREE.release();
}

static LIMIT: AtomicUsize = AtomicUsize::new(usize::MAX);

static EXHAUSTED: OnceLock<fn()> = OnceLock::new();

thread_local! {
    static PENDING: Cell<isize> = const { Cell::new(0) };
}

/// Calls `exhausted` on each thread that allocates while the process holds more than `limit` bytes, a web program's
/// `heap-hard-limit`. `exhausted` must not allocate.
pub fn limit_to(limit: usize, exhausted: fn()) {
    let _ = EXHAUSTED.set(exhausted);
    LIMIT.store(limit, Ordering::Relaxed);
}

/// The memory a program that sets no `heap-hard-limit` may hold: three quarters of the container's limit, cgroup v2's
/// `memory.max`, when it holds a number, else three quarters of the machine's memory.
#[must_use]
pub fn share() -> usize {
    let container = std::fs::read_to_string("/sys/fs/cgroup/memory.max").ok();
    if let Some(bytes) = container.and_then(|text| text.trim().parse::<usize>().ok()) {
        return bytes / 4 * 3;
    }
    // SAFETY: `sysconf` reads a setting of the system.
    let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
    // SAFETY: as above.
    let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };

    usize::try_from(pages).unwrap_or(0).saturating_mul(usize::try_from(size).unwrap_or(0)) / 4 * 3
}

/// The bytes the program holds, and the most it held.
pub(crate) fn held() -> (usize, usize) {
    let held = HELD.load(Ordering::Relaxed) + PENDING.get();
    let most = MOST.load(Ordering::Relaxed).max(held);

    (usize::try_from(held).unwrap_or(0), usize::try_from(most).unwrap_or(0))
}

/// Adds `change` bytes to what the process holds.
fn count(change: isize) {
    PENDING.with(|pending| {
        let held_back = pending.get().saturating_add(change);
        if held_back.saturating_abs() < STEP {
            pending.set(held_back);
            return;
        }
        pending.set(0);
        let held = HELD.fetch_add(held_back, Ordering::Relaxed).saturating_add(held_back);
        if change <= 0 {
            return;
        }
        MOST.fetch_max(held - UNWRITTEN.load(Ordering::Relaxed), Ordering::Relaxed);
        if usize::try_from(held).is_ok_and(|held| held > LIMIT.load(Ordering::Relaxed))
            && let Some(exhausted) = EXHAUSTED.get()
        {
            exhausted();
        }
    });
}

fn signed(size: usize) -> isize {
    isize::try_from(size).unwrap_or(isize::MAX)
}

/// What Rust allocates with.
pub(crate) struct Heap;

/// Where the memory for a layout comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    /// A list of pieces, of so many bytes.
    Piece(usize),
    /// So many whole pages.
    Pages(usize),
    /// A mapping of its own, of so many bytes.
    Mapping(usize),
    /// More of one of these, of which the part that starts at a multiple the others don't is given.
    Within,
}

#[inline(always)]
const fn source(layout: Layout) -> Source {
    let (size, align) = (layout.size(), layout.align());
    // What Rust allocates starts at a multiple of 16, as `malloc`'s does, which the unwinder's exception needs. A piece
    // for a size that is a multiple of 16 starts at one.
    let rounded = size.next_multiple_of(16);
    if is_piece(rounded) && align <= 16 {
        return Source::Piece(rounded);
    }
    if align > pages::PAGE || align > 16 && size + align <= pages::PAGE {
        return Source::Within;
    }

    if size < MAPPED { Source::Pages(pages::pages_for(size)) } else { Source::Mapping(mapping(size)) }
}

/// The layout around one that is given [`Source::Within`] it. The 8 bytes before that say where the whole starts.
const fn around(layout: Layout) -> Layout {
    // SAFETY: an alignment is a power of two, and no layout is as large as half of all memory.
    unsafe { Layout::from_size_align_unchecked(layout.size() + layout.align(), 16) }
}

// SAFETY: each piece is one no other holder has, at least as large and as aligned as its layout asks for: a run starts
// at a multiple of 16, and so does each of its pieces whose size is one. `source` says the same of one layout each time,
// so a piece goes back to where it came from.
unsafe impl GlobalAlloc for Heap {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if let Source::Piece(size) = source(layout) {
            return sharp_allocate(size);
        }

        larger(layout)
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let (memory, zeros) = match source(layout) {
            Source::Piece(size) => (sharp_allocate(size), false),
            Source::Pages(pages) => {
                count(signed(layout.size()));

                pages::take(pages)
            }
            Source::Mapping(size) => {
                chunks::give_empty(size);
                count(signed(layout.size()));
                give_spares();

                (map(size).map_or(null_mut(), NonNull::as_ptr), true)
            }
            Source::Within => (larger(layout), false),
        };
        if !zeros && !memory.is_null() {
            // SAFETY: the memory has room for the layout.
            unsafe { memory.write_bytes(0, layout.size()) };
        }

        memory
    }

    #[inline]
    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        if let Source::Piece(size) = source(layout) {
            // SAFETY: the caller's contract.
            return unsafe { sharp_free(memory, size) };
        }
        // SAFETY: the caller's contract.
        unsafe { give_larger(memory, layout) };
    }

    unsafe fn realloc(&self, memory: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller's contract: the size is one the alignment takes.
        let wanted = unsafe { Layout::from_size_align_unchecked(size, layout.align()) };
        match (source(layout), source(wanted)) {
            (Source::Piece(old), Source::Piece(new)) if bin_of(old) == bin_of(new) => return memory,
            (Source::Pages(old), Source::Pages(new)) => {
                if new > old {
                    chunks::give_empty(size - layout.size());
                    give_spares_beyond(size - layout.size());
                }
                // SAFETY: the caller's contract.
                let moved = unsafe { pages::resize(memory, old, new) };
                if new > old && !moved.is_null() {
                    pages::grew(moved, layout.size(), size);
                }
                count(signed(size) - signed(layout.size()));

                return moved;
            }
            #[cfg(target_os = "linux")]
            (Source::Mapping(old), Source::Mapping(new)) => {
                if new > old {
                    if grows_into_spare(memory as usize + old, new - old) {
                        mapping_grew(memory as usize, memory as usize, new - old);
                        count(signed(size) - signed(layout.size()));

                        return memory;
                    }
                    give_spares();
                    chunks::give_empty(new - old);
                }
                // SAFETY: the mapping is the memory's own, and its caller gives the old place up.
                let moved = unsafe { libc::mremap(memory.cast::<c_void>(), old, new, libc::MREMAP_MAYMOVE) };
                // The kernel moves no memory that lies in two of its mappings, as what grew into a spare may, so its
                // bytes are copied below.
                if !std::ptr::eq(moved, libc::MAP_FAILED) {
                    mapping_grew(memory as usize, moved as usize, new.saturating_sub(old));
                    count(signed(size) - signed(layout.size()));
                    widen(moved.cast(), new);

                    return moved.cast();
                }
            }
            _ => {}
        }
        // SAFETY: the caller's contract.
        let moved = unsafe { self.alloc(wanted) };
        if !moved.is_null() {
            // SAFETY: both hold the least of the two sizes, and are apart.
            unsafe { moved.copy_from_nonoverlapping(memory, layout.size().min(size)) };
            match source(wanted) {
                Source::Pages(_) if size > layout.size() => pages::grew(moved, layout.size(), size),
                Source::Mapping(_) if size > layout.size() => mapping_grew(0, moved as usize, size - layout.size()),
                _ => {}
            }
            // SAFETY: the caller's contract.
            unsafe { self.dealloc(memory, layout) };
        }

        moved
    }
}

/// Memory for a layout no piece holds.
#[inline(never)]
#[expect(clippy::cast_ptr_alignment, reason = "what is given within more starts at a multiple of 16")]
fn larger(layout: Layout) -> *mut u8 {
    match source(layout) {
        Source::Piece(size) => take(size),
        Source::Pages(pages) => {
            chunks::give_empty(layout.size());
            give_spares_beyond(layout.size());
            count(signed(layout.size()));

            pages::take(pages).0
        }
        Source::Mapping(size) => {
            chunks::give_empty(size);
            count(signed(layout.size()));

            mapped(size).map_or(null_mut(), NonNull::as_ptr)
        }
        Source::Within => {
            // SAFETY: the layout around is of some bytes.
            let whole = unsafe { Heap.alloc(around(layout)) };
            if whole.is_null() {
                return whole;
            }
            let given = whole.wrapping_add(layout.align() - whole.addr() % layout.align());
            // SAFETY: what is given starts 16 bytes or more into the whole, at a multiple of 16.
            unsafe { given.cast::<*mut u8>().sub(1).write(whole) };

            given
        }
    }
}

/// Takes back what [`larger`] gave for the layout.
///
/// # Safety
///
/// Nothing reads or writes the memory after this.
#[inline(never)]
#[expect(clippy::cast_ptr_alignment, reason = "what is given within more starts at a multiple of 16")]
unsafe fn give_larger(memory: *mut u8, layout: Layout) {
    match source(layout) {
        // SAFETY: the caller's contract above.
        Source::Piece(size) => unsafe { give(memory, size) },
        Source::Pages(pages) => {
            count(-signed(layout.size()));
            // SAFETY: the caller's contract above.
            unsafe { pages::give(memory, pages) };
        }
        Source::Mapping(size) => {
            mapping_grew(memory as usize, 0, 0);
            count(-signed(layout.size()));
            give_back(memory as usize, size);
        }
        Source::Within => {
            // SAFETY: `larger` wrote where the whole starts before what it gave.
            unsafe { Heap.dealloc(memory.cast::<*mut u8>().sub(1).read(), around(layout)) };
        }
    }
}

/// The memory of one of compiled code's objects, which holds anything. It gives no null.
///
/// It stays a call until a program and the runtime are optimized, so LLVM knows that the memory is new, and leaves out an
/// object that nothing reads.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn sharp_allocate(size: usize) -> *mut u8 {
    if is_piece(size) { take(size) } else { large(size) }
}

/// Takes back the memory of an object of `size` bytes.
///
/// # Safety
///
/// [`sharp_allocate`] gave it for as many bytes, and nothing reads or writes it after this.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn sharp_free(object: *mut u8, size: usize) {
    if is_piece(size) {
        // SAFETY: the caller's contract above.
        unsafe { give(object, size) }
    } else {
        // SAFETY: the caller's contract above, and `large` gave it for this layout.
        unsafe { Heap.dealloc(object, Layout::from_size_align_unchecked(size, 8)) }
    }
}

#[cold]
fn large(size: usize) -> *mut u8 {
    // SAFETY: no class is larger than memory, and an object starts at a multiple of 8.
    let memory = unsafe { Heap.alloc(Layout::from_size_align_unchecked(size, 8)) };
    if memory.is_null() {
        crate::throw::sharp_out_of_memory();
    }

    memory
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test stops on an answer it does not get")]
mod tests {
    use std::alloc::GlobalAlloc;
    use std::alloc::Layout;

    use super::Heap;
    use super::LARGEST;
    use super::MAPPED;
    use super::bin_of;
    use super::size_of_bin;

    #[test]
    fn each_size_has_a_piece_that_holds_it() {
        for size in 1..=LARGEST {
            let piece = size_of_bin(bin_of(size));
            assert!(piece >= size, "{size} bytes take {piece}");
            assert!(size < 16 || piece < size * 5 / 4 + 8, "{size} bytes take {piece}");
            assert!(!size.is_multiple_of(16) || piece.is_multiple_of(16), "{size} bytes take {piece}");
        }
    }

    /// What C's `malloc` gives, which the unwinder's exception and vector code read as 16 bytes at a time.
    #[test]
    fn every_block_of_rust_starts_at_a_multiple_of_16() {
        for align in [1, 2, 4, 8, 16] {
            let mut blocks = Vec::new();
            for size in (1..=LARGEST + 100).step_by(7).chain([MAPPED, MAPPED + 8]) {
                let layout = Layout::from_size_align(size, align).unwrap();
                // SAFETY: the layout has some bytes, and the test frees the block below with it.
                let block = unsafe { Heap.alloc(layout) };
                assert!(block.addr().is_multiple_of(16), "{size} bytes of alignment {align} start at {}", block.addr());
                // SAFETY: as above.
                let zeros = unsafe { Heap.alloc_zeroed(layout) };
                assert!(
                    zeros.addr().is_multiple_of(16),
                    "{size} zeroed bytes of alignment {align} start at {}",
                    zeros.addr()
                );
                // SAFETY: the block is the test's own, and the new size is one the alignment takes.
                let grown = unsafe { Heap.realloc(zeros, layout, size + 24) };
                assert!(
                    grown.addr().is_multiple_of(16),
                    "{size} grown bytes of alignment {align} start at {}",
                    grown.addr()
                );
                blocks.push((block, layout));
                blocks.push((grown, Layout::from_size_align(size + 24, align).unwrap()));
            }
            for (block, layout) in blocks {
                // SAFETY: each block came from this heap for its layout.
                unsafe { Heap.dealloc(block, layout) };
            }
        }
    }

    /// The panic object is the unwinder's, and it reads the object 16 bytes at a time.
    #[test]
    fn a_panic_is_caught_after_blocks_of_each_size_were_given_and_taken() {
        for size in 1..200usize {
            std::hint::black_box(vec![0u8; size]);
            let caught = std::panic::catch_unwind(|| std::panic::resume_unwind(Box::new(size)));
            assert_eq!(*caught.unwrap_err().downcast::<usize>().unwrap(), size);
        }
    }

    /// The kernel moves no memory that lies in two of its mappings, which is what grows into the place of another.
    #[test]
    fn memory_that_grew_into_a_spare_grows_on() {
        let layout = |size: usize| Layout::from_size_align(size, 8).unwrap();
        let mut held = [(std::ptr::null_mut::<u8>(), 0); 3];
        for round in 0..300 {
            let (start, size) = held[round % 3];
            // SAFETY: the memory is this test's own, which it reads and writes where it is each time.
            unsafe {
                if size == 0 {
                    held[round % 3] = (Heap.alloc(layout(MAPPED)), MAPPED);
                    held[round % 3].0.write_bytes(7, MAPPED);
                } else if size > MAPPED * 16 {
                    Heap.dealloc(start, layout(size));
                    held[round % 3] = (std::ptr::null_mut(), 0);
                } else {
                    let more = size + MAPPED * (1 + round % 5);
                    let grown = Heap.realloc(start, layout(size), more);
                    assert!(!grown.is_null(), "memory grows from {size} bytes to {more}");
                    assert_eq!(std::slice::from_raw_parts(grown, size), vec![7; size]);
                    grown.add(size).write_bytes(7, more - size);
                    held[round % 3] = (grown, more);
                }
            }
        }
    }

    #[test]
    fn large_memory_keeps_what_is_written_and_never_overlaps() {
        let mut state = 88_172_645_463_325_252u64;
        let mut next = |most: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;

            (state % most as u64) as usize
        };
        let layout = |size: usize| Layout::from_size_align(size, 8).unwrap();
        // SAFETY: the memory is this test's own, and holds as many bytes.
        let bytes = |start: *mut u8, size: usize| unsafe { std::slice::from_raw_parts_mut(start, size) };
        let mark = |start: *mut u8, size: usize, byte: u8| {
            bytes(start, size).iter_mut().step_by(4096).for_each(|at| *at = byte);
            bytes(start, size)[size - 1] = byte;
        };
        let holds =
            |start: *mut u8, size: usize, byte: u8| bytes(start, size).iter().step_by(4096).all(|&found| found == byte);
        let mut held: Vec<(*mut u8, usize, u8)> = Vec::new();
        for round in 0..2000u32 {
            let byte = (round % 251) as u8 + 1;
            let size = MAPPED + next(MAPPED * 8);
            match next(4) {
                0 | 1 if held.len() > 4 => {
                    let (start, size, byte) = held.swap_remove(next(held.len()));
                    assert!(holds(start, size, byte), "memory given back holds what was written");
                    // SAFETY: the test reads it no more.
                    unsafe { Heap.dealloc(start, layout(size)) };
                }
                2 if !held.is_empty() => {
                    let at = next(held.len());
                    let (start, old, byte) = held[at];
                    // SAFETY: the test reads the memory where it is then.
                    let moved = unsafe { Heap.realloc(start, layout(old), size) };
                    assert!(holds(moved, old.min(size), byte), "memory that grows keeps its bytes");
                    mark(moved, size, byte);
                    held[at] = (moved, size, byte);
                }
                3 => {
                    // SAFETY: the layout has some bytes.
                    let start = unsafe { Heap.alloc_zeroed(layout(size)) };
                    assert!(bytes(start, size).iter().all(|&byte| byte == 0), "memory asked for as zeros is");
                    mark(start, size, byte);
                    held.push((start, size, byte));
                }
                _ => {
                    // SAFETY: as above.
                    let start = unsafe { Heap.alloc(layout(size)) };
                    mark(start, size, byte);
                    held.push((start, size, byte));
                }
            }
        }
        for (start, size, byte) in held {
            assert!(holds(start, size, byte), "memory holds what was written to the end");
            // SAFETY: as above.
            unsafe { Heap.dealloc(start, layout(size)) };
        }
    }
}
