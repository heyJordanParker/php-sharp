use std::hash::BuildHasher;
use std::hash::Hasher;
use std::ptr::NonNull;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::AtomicPtr;
use std::sync::atomic::Ordering;

use foldhash::fast::FixedState;

use crate::bumpalloc::LeakyBumpAlloc;
use crate::image::Image;

/// Header that precedes the bytes of an interned [`Word`](crate::Word) entry.
///
/// Memory layout, written contiguously by the arena, with no padding between the header
/// and the bytes (entry alignment is the natural alignment of [`Entry`] itself, and the
/// bytes follow immediately):
///
/// ```text
/// | hash: u64 | len: u32 | is_lowercase: u32 | lowercase: AtomicPtr<Entry> | bytes: [u8; len] |
///   ^ Entry                                                                   ^ Entry::bytes()
/// ```
///
/// `lowercase` is the entry of the bytes' ASCII lowercase form, the entry itself when the bytes hold no ASCII uppercase
/// letter, or null until [`lowercase`] is first asked for it. `is_lowercase` is 1 in an entry of an
/// [`Image`](crate::image::Image) whose bytes hold no such letter, so nothing writes its link, which would copy the page
/// of the program's file it is on.
#[repr(C, align(8))]
pub(crate) struct Entry {
    pub(crate) hash: u64,
    pub(crate) len: u32,
    is_lowercase: u32,
    lowercase: AtomicPtr<Entry>,
}

/// The size of an entry's header, before its bytes, which an [`Image`](crate::image::Image) is built with whatever
/// platform it is for.
pub(crate) const ENTRY_BYTES: usize = 24;

const _: () = assert!(std::mem::size_of::<Entry>() == ENTRY_BYTES && std::mem::align_of::<Entry>() == 8);

/// The entry of `bytes`, which hash to `hash`, as an [`Image`](crate::image::Image) holds it.
#[allow(clippy::expect_used)]
pub(crate) fn encode_entry(bytes: &[u8], hash: u64) -> Vec<u8> {
    let mut entry = Vec::with_capacity(ENTRY_BYTES + bytes.len());
    entry.extend(hash.to_le_bytes());
    entry.extend(u32::try_from(bytes.len()).expect("word length exceeds u32::MAX").to_le_bytes());
    entry.extend(u32::from(!bytes.iter().any(u8::is_ascii_uppercase)).to_le_bytes());
    entry.extend([0; 8]);
    entry.extend(bytes);

    entry
}

impl Entry {
    /// Returns the interned byte slice that follows an entry's header in the arena.
    ///
    /// Takes a raw pointer rather than `&self` on purpose: a `&Entry` carries provenance
    /// over only the header, so reading the trailing bytes through it is out of bounds
    /// under Stacked Borrows. `ptr` comes straight from the arena allocation and carries
    /// provenance over the whole header-plus-bytes block.
    ///
    /// # Safety
    ///
    /// `ptr` must point at an `Entry` produced by the interner: a header followed by `len`
    /// initialized bytes inside the leaked arena, with provenance over that whole block.
    #[allow(clippy::multiple_unsafe_ops_per_block)]
    pub(crate) unsafe fn bytes(ptr: *const Entry) -> &'static [u8] {
        // SAFETY: `ptr` is a valid pointer to an `Entry` header, so reading the `len` field is safe.
        unsafe {
            let len = (*ptr).len as usize;
            let data = ptr.cast::<u8>().add(std::mem::size_of::<Entry>());
            std::slice::from_raw_parts(data, len)
        }
    }
}

/// Number of shards. Each shard owns its own table, arena and writer lock, so concurrent insertions rarely contend.
const NUM_SHARDS: usize = 64;

/// Initial table capacity (slots) per shard. A run touches every page of the tables whatever it interns, so they hold
/// the words of a small run, and a larger one grows them.
const INITIAL_TABLE_CAPACITY: usize = 1 << 10; // 1K slots/shard, 64K total

/// Initial bytes per shard arena. Grows by doubling on overflow.
const INITIAL_ARENA_BYTES: usize = 64 * 1024;

/// An open-addressed table of pointers to entries in the arena. Null is the sentinel for an empty slot, and a slot
/// once filled never changes, so a reader probes it without a lock.
struct Table {
    slots: Box<[AtomicPtr<Entry>]>,
    mask: usize,
}

impl Table {
    fn new(capacity: usize) -> Table {
        // SAFETY: an `AtomicPtr<Entry>` has the representation of a raw pointer, and the all-zero pointer is null, the
        // empty-slot sentinel `find` and `grow` test for, so the zeroed slots are initialized empty slots.
        let slots = unsafe { Box::<[AtomicPtr<Entry>]>::new_zeroed_slice(capacity).assume_init() };

        Table { slots, mask: capacity - 1 }
    }

    /// Finds the entry of `bytes` in this table, or the empty slot a new entry of them goes in.
    #[allow(clippy::multiple_unsafe_ops_per_block)]
    fn find(&self, bytes: &[u8], hash: u64) -> Result<NonNull<Entry>, usize> {
        let mut pos = (hash as usize) & self.mask;
        let mut probe: usize = 0;

        loop {
            // SAFETY: `pos` is masked with `self.mask = slots.len() - 1`, so it is always within bounds of `slots`.
            let slot = unsafe { self.slots.get_unchecked(pos) }.load(Ordering::Acquire);
            if slot.is_null() {
                return Err(pos);
            }

            // SAFETY: every non-null slot points at an `Entry` written in full before the release store that published
            // it, which the acquire load above synchronizes with; the arena outlives the program. Reading the header
            // fields and trailing bytes through the raw `slot` keeps its whole-block provenance (see `Entry::bytes`).
            let matched =
                unsafe { (*slot).hash == hash && (*slot).len as usize == bytes.len() && Entry::bytes(slot) == bytes };

            if matched {
                // SAFETY: `slot` was checked non-null above.
                return Ok(unsafe { NonNull::new_unchecked(slot) });
            }

            probe += 1;
            debug_assert!(probe <= self.mask, "interner probe walked the entire table");
            pos = (pos + probe) & self.mask;
        }
    }
}

/// What only the shard's writer, under its lock, changes: the count of entries and the arenas.
struct Writer {
    num_entries: usize,
    /// Current arena. Old arenas are kept alive in [`Writer::old_allocs`] so previously-handed-out pointers remain valid
    /// for the lifetime of the process.
    alloc: LeakyBumpAlloc,
    old_allocs: Vec<LeakyBumpAlloc>,
}

// SAFETY: A `Writer` owns its arenas exclusively, and the surrounding `Mutex` ensures only one thread mutates them at a
// time. The arenas are leaked, so the pointers into them outlive every thread.
unsafe impl Send for Writer {}

struct Shard {
    /// The current table. Only the writer, under its lock, replaces it, and a table it replaces is leaked, as the arena
    /// is, since a reader may still be probing it.
    table: AtomicPtr<Table>,
    writer: Mutex<Writer>,
}

impl Shard {
    fn new() -> Shard {
        Shard {
            table: AtomicPtr::new(Box::into_raw(Box::new(Table::new(INITIAL_TABLE_CAPACITY)))),
            writer: Mutex::new(Writer {
                num_entries: 0,
                alloc: LeakyBumpAlloc::new(INITIAL_ARENA_BYTES, std::mem::align_of::<Entry>()),
                old_allocs: Vec::new(),
            }),
        }
    }

    fn table(&self) -> &Table {
        // SAFETY: the table pointer always holds a table this shard allocated and never frees.
        unsafe { &*self.table.load(Ordering::Acquire) }
    }

    /// Finds the entry of `bytes`, or inserts one and returns its pointer. The returned pointer is stable for the
    /// lifetime of the process.
    #[allow(clippy::expect_used)]
    fn intern(&self, bytes: &[u8], hash: u64) -> NonNull<Entry> {
        if let Ok(entry) = self.table().find(bytes, hash) {
            return entry;
        }

        // `expect` is acceptable here: a poisoned mutex means another thread panicked while holding the writer lock,
        // which is an unrecoverable invariant violation.
        let mut writer = self.writer.lock().expect("interner shard mutex poisoned");
        // Under the lock the table is the writer's own, so a second find sees every entry and gives the slot to fill.
        let table = self.table();
        let pos = match table.find(bytes, hash) {
            Ok(entry) => return entry,
            Err(pos) => pos,
        };

        let entry = writer.allocate(bytes, hash);
        // SAFETY: `pos` is within `slots` bounds, as `find` gave it.
        unsafe { table.slots.get_unchecked(pos) }.store(entry.as_ptr(), Ordering::Release);
        writer.num_entries += 1;
        if writer.num_entries * 2 > table.mask {
            self.grow(table);
        }

        entry
    }

    /// Doubles the table and re-inserts every existing pointer into the new one, which it then publishes. Existing
    /// arena pointers are unchanged: only the index table grows. Called with the writer lock held.
    fn grow(&self, table: &Table) {
        let grown = Table::new((table.mask + 1) * 2);
        for slot in &table.slots {
            let ptr = slot.load(Ordering::Relaxed);
            if ptr.is_null() {
                continue;
            }

            // SAFETY: every non-null slot is a pointer to an `Entry` previously written by `allocate`; the arena is
            // leaky so the pointer is still valid.
            let hash = unsafe { (*ptr).hash };
            let mut pos = (hash as usize) & grown.mask;
            let mut probe: usize = 0;
            while !grown.slots[pos].load(Ordering::Relaxed).is_null() {
                probe += 1;
                debug_assert!(probe <= grown.mask, "grow probe walked the entire table");
                pos = (pos + probe) & grown.mask;
            }

            grown.slots[pos].store(ptr, Ordering::Relaxed);
        }

        self.table.store(Box::into_raw(Box::new(grown)), Ordering::Release);
    }
}

impl Writer {
    /// Writes a new entry of `bytes` into the arena and returns its pointer.
    #[allow(clippy::multiple_unsafe_ops_per_block)]
    #[allow(clippy::cast_ptr_alignment)]
    #[allow(clippy::expect_used)]
    fn allocate(&mut self, bytes: &[u8], hash: u64) -> NonNull<Entry> {
        let entry_size = std::mem::size_of::<Entry>() + bytes.len();
        let aligned_size = round_up(entry_size, std::mem::align_of::<Entry>());
        if self.alloc.allocated() + aligned_size > self.alloc.capacity() {
            // `expect` here: doubling a usize past `usize::MAX` is impossible while the
            // process has free virtual memory; this is a programmer-bug guard, not runtime.
            let new_capacity =
                self.alloc.capacity().checked_mul(2).expect("arena capacity doubled overflow").max(aligned_size);
            let new_alloc = LeakyBumpAlloc::new(new_capacity, std::mem::align_of::<Entry>());
            let old_alloc = std::mem::replace(&mut self.alloc, new_alloc);
            self.old_allocs.push(old_alloc);
        }

        // SAFETY: `allocate` returns a pointer to a freshly-reserved `aligned_size`-byte block
        // inside the current arena. The block is aligned to `align_of::<Entry>()` (matching
        // the arena's construction), so casting to `*mut Entry` is sound.
        let ptr = unsafe { self.alloc.allocate(aligned_size) }.cast::<Entry>();
        // SAFETY: `ptr` is the freshly-reserved aligned block. We write the header followed
        // by exactly `bytes.len()` bytes; the offset `size_of::<Entry>()` stays inside the
        // `aligned_size` region we just reserved.
        unsafe {
            std::ptr::write(
                ptr,
                Entry {
                    hash,
                    len: u32::try_from(bytes.len()).expect("word length exceeds u32::MAX"),
                    is_lowercase: 0,
                    lowercase: AtomicPtr::new(std::ptr::null_mut()),
                },
            );

            let dest_ptr = ptr.cast::<u8>().add(std::mem::size_of::<Entry>());
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), dest_ptr, bytes.len());
        }

        // SAFETY: `ptr` was just written-to and is non-null (allocation didn't return null —
        // OOM aborts inside `LeakyBumpAlloc::allocate`).
        unsafe { NonNull::new_unchecked(ptr) }
    }
}

/// Global interner. Shards are lazily initialized on first use through the
/// surrounding [`OnceLock`].
struct Interner {
    /// The words it started with, which no shard holds.
    image: Option<Image>,
    shards: [Shard; NUM_SHARDS],
}

impl Interner {
    fn new(image: Option<Image>) -> Interner {
        Interner { image, shards: std::array::from_fn(|_| Shard::new()) }
    }
}

static INTERNER: OnceLock<Interner> = OnceLock::new();

fn interner() -> &'static Interner {
    INTERNER.get_or_init(|| Interner::new(None))
}

/// Starts the interner with the words of `image`, and says whether it holds them, as [`Image::install`] says.
pub(crate) fn start_with(image: Image) -> bool {
    INTERNER
        .get_or_init(|| Interner::new(Some(image).filter(|image| image.hashes_alike())))
        .image
        .is_some_and(|held| held.is(image))
}

/// The hash of `bytes`, which their entry holds.
pub(crate) fn hash(bytes: &[u8]) -> u64 {
    let mut hasher = FixedState::default().build_hasher();
    hasher.write(bytes);

    hasher.finish()
}

/// Hashes `bytes` and returns the canonical entry pointer for them. Subsequent calls
/// with the same bytes return the same pointer.
pub(crate) fn intern(bytes: &[u8]) -> NonNull<Entry> {
    let interner = interner();
    let hash = hash(bytes);
    if let Some(entry) = interner.image.and_then(|image| image.find(bytes, hash)) {
        return entry;
    }

    let shard_idx = (hash >> (u64::BITS as usize - SHARD_BITS)) as usize;
    interner.shards[shard_idx].intern(bytes, hash)
}

/// Returns the entry of the ASCII lowercase form of the entry `entry`'s bytes. The first call for an entry finds or
/// interns that form and links the entry to it, and every later call reads the link. Two threads that race on the first
/// call link the same pointer, as interning is canonical.
pub(crate) fn lowercase(entry: NonNull<Entry>) -> NonNull<Entry> {
    // SAFETY: `entry` points at an `Entry` the interner wrote or an image holds, which lives for the process.
    let Entry { is_lowercase, lowercase: link, .. } = unsafe { entry.as_ref() };
    if *is_lowercase == 1 {
        return entry;
    }
    if let Some(lowercase) = NonNull::new(link.load(Ordering::Acquire)) {
        return lowercase;
    }

    // SAFETY: as above, the entry's trailing bytes are initialized and live for the process.
    let bytes = unsafe { Entry::bytes(entry.as_ptr()) };
    let lowercase = if bytes.iter().any(u8::is_ascii_uppercase) { intern_lowercase(bytes) } else { entry };
    link.store(lowercase.as_ptr(), Ordering::Release);

    lowercase
}

/// Interns the ASCII lowercase form of `bytes`.
fn intern_lowercase(bytes: &[u8]) -> NonNull<Entry> {
    const STACK_BUFFER: usize = 256;

    if bytes.len() <= STACK_BUFFER {
        let mut buffer = [0u8; STACK_BUFFER];
        for (lowercase, byte) in buffer.iter_mut().zip(bytes) {
            *lowercase = byte.to_ascii_lowercase();
        }

        return intern(&buffer[..bytes.len()]);
    }

    intern(&bytes.to_ascii_lowercase())
}

/// Top-bits shift count for shard selection. Top bits of the hash, not the low bits,
/// because the low bits are also used for in-shard table indexing.
const SHARD_BITS: usize = 6; // log2(NUM_SHARDS)

const _: () = assert!(1 << SHARD_BITS == NUM_SHARDS, "SHARD_BITS must match NUM_SHARDS");

#[inline]
fn round_up(n: usize, align: usize) -> usize {
    debug_assert!(align.is_power_of_two(), "alignment must be a power of two");
    (n + align - 1) & !(align - 1)
}
