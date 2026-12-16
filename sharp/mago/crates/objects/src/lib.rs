//! A content-addressed store of objects, as Git's object database keeps them: each object is a blob of bytes, or a tree
//! that names blobs and trees, stored once, under the hash of its kind and bytes. A tree whose few entries change is
//! written again as a new tree beside the objects it keeps, so a store writes only what changed. A ref file names a
//! root tree, and [`Objects::collect`] deletes each loose object no root reaches, as `git prune` does, and packs the
//! objects the roots reach into one file once the loose ones or the packs are many, as `git gc --auto` does, so a reader
//! opens one pack in place of a file for each object. A [`Batch`] writes every object it adds as one pack, as Git's
//! object-database transaction writes every object of one `git add`, so a writer of many objects makes two files, and
//! writes a batch of fewer objects than Git's `transfer.unpackLimit` loose, as `git fetch` unpacks a small fetch, so a
//! store that takes a few objects at a time gains no pack each time. A blob larger than [`CHUNK`] is stored as the
//! chunks of its bytes, as IPFS stores a file, so a blob written again with one change in place adds the chunk that
//! holds it.

// A pack and its index are files of fixed byte order, as a compiled file is.
#![allow(clippy::big_endian_bytes, clippy::little_endian_bytes)]
#![expect(
    clippy::disallowed_types,
    reason = "the engine builds this crate offline from ext/sharp/vendor, without mago-hash, and the one walk of its set sorts the objects first"
)]

use std::collections::BTreeMap;
use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io;
use std::io::Seek as _;
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::RwLock;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use memmap2::Mmap;

/// The start of the name of a file [`Objects`] writes before it renames it to its object's name.
const TEMPORARY_PREFIX: &str = "tmp_obj_";

/// The files this process wrote, so each write's temporary file has a name of its own.
static WRITES: AtomicU64 = AtomicU64::new(0);

/// The name of an object: the BLAKE3 hash of its kind, its length and its bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObjectId([u8; 32]);

impl ObjectId {
    /// The ID that `hex` spells in 64 lowercase hexadecimal digits, or none.
    #[must_use]
    pub fn from_hex(hex: &str) -> Option<Self> {
        let digits = hex.as_bytes();
        if digits.len() != 64 {
            return None;
        }
        let mut id = [0; 32];
        for (byte, [high, low]) in id.iter_mut().zip(digits.as_chunks::<2>().0) {
            *byte = (digit(*high)? << 4) | digit(*low)?;
        }

        Some(Self(id))
    }

    /// The ID of the blob of `bytes`, which a store gives it when it writes them, so a value's stored copy is named
    /// before any store holds it: the hash of the bytes, or of the list of their chunks' IDs when they are more than
    /// [`CHUNK`].
    #[must_use]
    pub fn of_blob(bytes: &[u8]) -> Self {
        if bytes.len() > CHUNK {
            let (_, list) = chunk_list(bytes);
            return object_id(&header(Stored::Chunks, list.len()), &list);
        }

        object_id(&header(Stored::Blob, bytes.len()), bytes)
    }

    /// The ID whose 32 bytes are `bytes`, as [`Self::as_bytes`] gives them.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The ID's 32 bytes, the hash it is.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// The value of `byte`, a lowercase hexadecimal digit, or none.
fn digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ObjectId({self})")
    }
}

/// The kind of an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Bytes.
    Blob,
    /// A [`Tree`].
    Tree,
}

impl Kind {
    /// The mode a tree's entry names an object of this kind by, as Git's trees do.
    fn mode(self) -> &'static [u8] {
        match self {
            Kind::Blob => b"100644",
            Kind::Tree => b"40000",
        }
    }
}

/// How the store holds an object: as a blob or a tree of its own bytes, or as the chunks of a blob's bytes, whose
/// content is the ID of each chunk, a blob, in order, under the ID of the whole blob.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stored {
    Blob,
    Tree,
    Chunks,
}

impl From<Kind> for Stored {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Blob => Stored::Blob,
            Kind::Tree => Stored::Tree,
        }
    }
}

impl Stored {
    /// The word an object's header names how it is stored by, as Git's names its kind.
    fn word(self) -> &'static [u8] {
        match self {
            Stored::Blob => b"blob",
            Stored::Tree => b"tree",
            Stored::Chunks => b"chunks",
        }
    }

    /// The type a pack's entry names it by, as Git's pack names a tree 2 and a blob 3.
    fn number(self) -> u8 {
        match self {
            Stored::Tree => 2,
            Stored::Blob => 3,
            Stored::Chunks => 4,
        }
    }

    /// The way of storing whose [`Self::number`] is `number`.
    fn of_number(number: u8) -> Option<Self> {
        [Stored::Tree, Stored::Blob, Stored::Chunks].into_iter().find(|stored| stored.number() == number)
    }

    /// The way of storing whose [`Self::word`] is `word`.
    fn of_word(word: &[u8]) -> Option<Self> {
        [Stored::Tree, Stored::Blob, Stored::Chunks].into_iter().find(|stored| stored.word() == word)
    }
}

/// The size past which a blob is stored as chunks of this size, the last one shorter, as IPFS's fixed-size chunker
/// cuts a file.
const CHUNK: usize = 64 * 1024;

/// The ID of each [`CHUNK`] of `bytes`, a blob stored as chunks, and the content of the object that lists them.
fn chunk_list(bytes: &[u8]) -> (Vec<ObjectId>, Vec<u8>) {
    let ids: Vec<ObjectId> = bytes.chunks(CHUNK).map(ObjectId::of_blob).collect();
    let list = ids.iter().flat_map(|id| id.0).collect();

    (ids, list)
}

/// Stores `bytes` through `put`, which writes an object unless the store holds it, and gives the blob's ID: one blob of
/// them, or, when they are more than [`CHUNK`], a blob of each chunk and the list of them, whose ID names the blob, as
/// the root of an IPFS file's chunks names the file. `holds` says whether the store holds an object already.
fn put_blob(
    bytes: &[u8],
    holds: impl Fn(ObjectId) -> io::Result<bool>,
    mut put: impl FnMut(Stored, ObjectId, &[u8]) -> io::Result<()>,
) -> io::Result<ObjectId> {
    if bytes.len() <= CHUNK {
        let id = ObjectId::of_blob(bytes);
        put(Stored::Blob, id, bytes)?;
        return Ok(id);
    }
    let (ids, list) = chunk_list(bytes);
    let id = object_id(&header(Stored::Chunks, list.len()), &list);
    if !holds(id)? {
        for (chunk, chunk_id) in bytes.chunks(CHUNK).zip(ids) {
            put(Stored::Blob, chunk_id, chunk)?;
        }
        put(Stored::Chunks, id, &list)?;
    }

    Ok(id)
}

/// How many objects a batch holds at least to be written as a pack, as Git's `transfer.unpackLimit` sets it.
const UNPACK_LIMIT: usize = 100;

/// A tree: the kind and ID of the object each name names, in name order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tree(BTreeMap<Vec<u8>, (Kind, ObjectId)>);

impl Tree {
    /// A tree that names nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Names the object `id`, of `kind`, `name`, which holds no `/` and no NUL byte, in place of what it named.
    pub fn insert(&mut self, name: impl Into<Vec<u8>>, kind: Kind, id: ObjectId) {
        self.0.insert(name.into(), (kind, id));
    }

    /// Names nothing `name`.
    pub fn remove(&mut self, name: &[u8]) {
        self.0.remove(name);
    }

    /// The kind and ID of the object `name` names.
    #[must_use]
    pub fn get(&self, name: &[u8]) -> Option<(Kind, ObjectId)> {
        self.0.get(name).copied()
    }

    /// Each name, with the kind and ID of the object it names, in name order.
    pub fn iter(&self) -> impl Iterator<Item = (&[u8], Kind, ObjectId)> {
        self.0.iter().map(|(name, (kind, id))| (name.as_slice(), *kind, *id))
    }

    /// How many names the tree holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the tree names nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The tree's bytes, as Git encodes a tree: each entry's mode, a space, its name, a NUL byte and its object's ID.
    fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.0.len() * 48);
        for (name, (kind, id)) in &self.0 {
            bytes.extend_from_slice(kind.mode());
            bytes.push(b' ');
            bytes.extend_from_slice(name);
            bytes.push(0);
            bytes.extend_from_slice(&id.0);
        }

        bytes
    }

    /// The tree `bytes` encode, as [`Self::encode`] encodes it.
    ///
    /// # Errors
    ///
    /// Returns [`io::ErrorKind::InvalidData`] when `bytes` encode no tree.
    fn decode(mut bytes: &[u8]) -> io::Result<Self> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "an object of the store is no tree");
        let mut tree = Self::new();
        while !bytes.is_empty() {
            let space = bytes.iter().position(|byte| *byte == b' ').ok_or_else(invalid)?;
            let kind = match &bytes[..space] {
                mode if mode == Kind::Blob.mode() => Kind::Blob,
                mode if mode == Kind::Tree.mode() => Kind::Tree,
                _ => return Err(invalid()),
            };
            bytes = &bytes[space + 1..];
            let end = bytes.iter().position(|byte| *byte == 0).ok_or_else(invalid)?;
            let name = bytes[..end].to_vec();
            let id = bytes.get(end + 1..end + 33).ok_or_else(invalid)?;
            tree.insert(name, kind, ObjectId(id.try_into().map_err(|_| invalid())?));
            bytes = &bytes[end + 33..];
        }

        Ok(tree)
    }
}

/// How many loose objects a store holds before [`Objects::collect`] packs them, as Git's `gc.auto` sets it.
const GC_AUTO: usize = 6700;

/// The fan-out folder whose entries estimate how many loose objects a store holds, as `git gc --auto` counts the
/// objects of `objects/17` and multiplies them by the 256 folders.
const GC_AUTO_SAMPLE: &str = "17";

/// How many packs a store holds before [`Objects::collect`] packs them into one, as Git's `gc.autoPackLimit` sets it.
const GC_AUTO_PACK_LIMIT: usize = 50;

/// The folder of a store that holds its packs, as `.git/objects/pack` does.
const PACK_FOLDER: &str = "pack";

/// The bytes that start a pack, as they start Git's.
const PACK_SIGNATURE: &[u8; 4] = b"PACK";

/// The bytes that start a pack's index, as they start Git's version 2 index.
const INDEX_SIGNATURE: &[u8; 4] = b"\xfftOc";

/// The version of a pack and of its index, as Git's.
const PACK_VERSION: u32 = 2;

/// A pack of a store, as Git's packfile holds a store's objects in one file, with an index of where each one starts.
///
/// It is Git's format without its compression and its deltas, with 32-byte BLAKE3 IDs, 64-bit offsets, and its numbers
/// little-endian, as the compiled files' headers keep theirs. The pack's file is mapped once it opens, as Git maps its
/// packs, so a read copies an object's content from the mapping with no call to the system.
#[derive(Debug)]
struct Pack {
    /// The pack's file, mapped.
    map: Mmap,
    /// The ID of each object the pack holds, in ID order, with the offset of its entry in the pack.
    entries: Vec<(ObjectId, u64)>,
    /// The pack's file and its index's file.
    paths: [PathBuf; 2],
}

impl Pack {
    /// The pack whose index is the file at `index`, beside the pack of the same name.
    fn open(index: &Path) -> io::Result<Self> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, format!("{} is no index", index.display()));
        let bytes = fs::read(index)?;
        let version = PACK_VERSION.to_le_bytes();
        if bytes.get(..4) != Some(INDEX_SIGNATURE.as_slice()) || bytes.get(4..8) != Some(version.as_slice()) {
            return Err(invalid());
        }
        let count = usize::try_from(read_u32(&bytes, 8 + 255 * 4).ok_or_else(invalid)?).map_err(|_| invalid())?;
        let ids = 8 + 256 * 4;
        let offsets = ids + count * 32;
        let (ids, _) = bytes.get(ids..offsets).ok_or_else(invalid)?.as_chunks::<32>();
        let (offsets, _) = bytes.get(offsets..offsets + count * 8).ok_or_else(invalid)?.as_chunks::<8>();
        let entries =
            ids.iter().zip(offsets).map(|(id, offset)| (ObjectId(*id), u64::from_le_bytes(*offset))).collect();
        let pack = index.with_extension("pack");
        let file = fs::File::open(&pack)?;
        // SAFETY: a pack's file is never written or truncated once it is in the store's pack folder: a batch and a repack
        // each write a new file and rename it in, and a repack's delete of an old one leaves its mapping readable.
        let map = unsafe { Mmap::map(&file)? };

        Ok(Self { map, entries, paths: [pack, index.to_path_buf()] })
    }

    /// The kind and content of the object `id`, when the pack holds it.
    fn read(&self, id: ObjectId) -> io::Result<Option<(Stored, Vec<u8>)>> {
        let Ok(found) = self.entries.binary_search_by_key(&id, |(entry, _)| *entry) else {
            return Ok(None);
        };
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, format!("object {id} of a pack is damaged"));
        let offset = usize::try_from(self.entries[found].1).map_err(|_| invalid())?;
        let entry = self.map.get(offset..).ok_or_else(invalid)?;
        let (kind, size, header_length) = parse_entry_header(entry).ok_or_else(invalid)?;
        let size = usize::try_from(size).map_err(|_| invalid())?;
        let content = entry.get(header_length..header_length + size).ok_or_else(invalid)?;

        Ok(Some((kind, content.to_vec())))
    }

    /// How the pack stores the object `id`, when it holds it.
    fn stored(&self, id: ObjectId) -> Option<Stored> {
        let found = self.entries.binary_search_by_key(&id, |(entry, _)| *entry).ok()?;
        let entry = self.map.get(usize::try_from(self.entries[found].1).ok()?..)?;

        Some(parse_entry_header(entry)?.0)
    }
}

/// `count` as a `u64`, which holds every length a store writes.
fn to_u64(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

/// The little-endian `u32` of `bytes` at `at`.
fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// The header of a pack's entry, as Git writes it: the kind's number, 2 for a tree and 3 for a blob, and the content's
/// size in groups of 7 bits, the first group of 4, each byte but the last with its high bit set.
fn entry_header(stored: Stored, size: usize) -> Vec<u8> {
    let number = stored.number();
    let mut size = to_u64(size);
    let mut byte = (number << 4) | u8::try_from(size & 0x0f).unwrap_or_default();
    size >>= 4;
    let mut header = Vec::with_capacity(10);
    while size > 0 {
        header.push(byte | 0x80);
        byte = u8::try_from(size & 0x7f).unwrap_or_default();
        size >>= 7;
    }
    header.push(byte);

    header
}

/// The kind, the content's size and the header's length of the entry whose header `bytes` start with.
fn parse_entry_header(bytes: &[u8]) -> Option<(Stored, u64, usize)> {
    let first = *bytes.first()?;
    let kind = Stored::of_number((first >> 4) & 0x07)?;
    let mut size = u64::from(first & 0x0f);
    let mut shift = 4;
    let mut length = 1;
    let mut byte = first;
    while byte & 0x80 != 0 {
        byte = *bytes.get(length)?;
        size |= u64::from(byte & 0x7f) << shift;
        shift += 7;
        length += 1;
    }

    Some((kind, size, length))
}

/// A store of objects in a folder, as `.git/objects` holds them.
///
/// Each loose object is in a file of the fan-out folder its ID's first two digits name, named by the rest of its ID, and
/// the others are in the packs of its [`PACK_FOLDER`].
#[derive(Debug)]
pub struct Objects {
    folder: PathBuf,
    /// The store's packs, read on the first read that needs them, which every read shares under the read lock.
    packs: RwLock<Option<Arc<[Pack]>>>,
}

impl Objects {
    /// The store in `folder`, which a first write makes.
    #[must_use]
    pub fn at(folder: impl Into<PathBuf>) -> Self {
        Self { folder: folder.into(), packs: RwLock::default() }
    }

    /// The store's folder.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Writes `bytes` as a blob, unless the store holds that blob already, and gives its ID.
    ///
    /// # Errors
    ///
    /// Returns the error of writing the object's file.
    pub fn write_blob(&self, bytes: &[u8]) -> io::Result<ObjectId> {
        put_blob(bytes, |id| self.holds(id), |stored, id, content| self.write(stored, id, content))
    }

    /// Writes `tree`, unless the store holds that tree already, and gives its ID.
    ///
    /// # Errors
    ///
    /// Returns the error of writing the object's file.
    pub fn write_tree(&self, tree: &Tree) -> io::Result<ObjectId> {
        let content = tree.encode();
        let id = object_id(&header(Stored::Tree, content.len()), &content);
        self.write(Stored::Tree, id, &content)?;

        Ok(id)
    }

    /// The bytes of the blob `id`.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the object, and [`io::ErrorKind::InvalidData`] when it is no blob.
    pub fn read_blob(&self, id: ObjectId) -> io::Result<Vec<u8>> {
        self.read(Kind::Blob, id)
    }

    /// The tree `id`.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the object, and [`io::ErrorKind::InvalidData`] when it is no tree.
    pub fn read_tree(&self, id: ObjectId) -> io::Result<Tree> {
        Tree::decode(&self.read(Kind::Tree, id)?)
    }

    /// The store's packs, as their indexes name them, largest first by the objects each holds and by index file name
    /// between two of one size, so every process searches them in one order, the pack that answers most reads first,
    /// and a read costs the same in every run.
    fn packs(&self) -> io::Result<Arc<[Pack]>> {
        if let Some(packs) = self.packs.read().unwrap_or_else(PoisonError::into_inner).as_ref() {
            return Ok(Arc::clone(packs));
        }
        let mut packs = self.packs.write().unwrap_or_else(PoisonError::into_inner);
        if let Some(packs) = packs.as_ref() {
            return Ok(Arc::clone(packs));
        }
        let mut loaded = Vec::new();
        match fs::read_dir(self.folder.join(PACK_FOLDER)) {
            Ok(entries) => {
                for entry in entries {
                    let path = entry?.path();
                    if path.extension().is_some_and(|extension| extension == "idx") {
                        loaded.push(Pack::open(&path)?);
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        loaded.sort_by_key(|pack| (std::cmp::Reverse(pack.entries.len()), pack.paths[1].clone()));
        let loaded: Arc<[Pack]> = loaded.into();
        *packs = Some(Arc::clone(&loaded));

        Ok(loaded)
    }

    /// Writes `content` as the object `id`, stored as `stored`, unless the store holds it: its header, the word of how
    /// it is stored, a space, the content's length and a NUL byte, then the content, written into a file of its own that
    /// is then renamed to the object's name, so a reader finds the whole object or none.
    fn write(&self, stored: Stored, id: ObjectId, content: &[u8]) -> io::Result<()> {
        if self.holds(id)? {
            return Ok(());
        }
        let header = header(stored, content.len());
        let path = self.path(id);
        fs::create_dir_all(path.parent().unwrap_or(&self.folder))?;
        let temporary = self.temporary();
        let mut file = fs::File::create(&temporary)?;
        file.write_all(&header)?;
        file.write_all(content)?;
        drop(file);
        fs::rename(&temporary, &path)?;

        Ok(())
    }

    /// Whether a pack of the store or a loose file holds the object `id`.
    fn holds(&self, id: ObjectId) -> io::Result<bool> {
        Ok(self.packs()?.iter().any(|pack| pack.entries.binary_search_by_key(&id, |(entry, _)| *entry).is_ok())
            || self.path(id).exists())
    }

    /// A new file's name in the store's folder, for a write to rename once it is whole.
    fn temporary(&self) -> PathBuf {
        self.folder.join(format!("{TEMPORARY_PREFIX}{}_{}", std::process::id(), WRITES.fetch_add(1, Ordering::Relaxed)))
    }

    /// The content of the object `id`, of `kind`, from a pack that holds it, as Git looks in its packs first, or else
    /// from its loose file, a blob stored as chunks joined from them.
    fn read(&self, kind: Kind, id: ObjectId) -> io::Result<Vec<u8>> {
        let (stored, content) = self.read_any(id)?;
        match (kind, stored) {
            (Kind::Blob, Stored::Blob) | (Kind::Tree, Stored::Tree) => Ok(content),
            (Kind::Blob, Stored::Chunks) => {
                let mut joined = Vec::new();
                for chunk in content.as_chunks::<32>().0 {
                    joined.extend(self.read(Kind::Blob, ObjectId(*chunk))?);
                }

                Ok(joined)
            }
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, format!("object {id} of the store is no {kind:?}"))),
        }
    }

    /// How the store holds the object `id`, and its content as stored.
    fn read_any(&self, id: ObjectId) -> io::Result<(Stored, Vec<u8>)> {
        for pack in self.packs()?.iter() {
            if let Some(found) = pack.read(id)? {
                return Ok(found);
            }
        }
        let mut bytes = fs::read(self.path(id))?;
        let (stored, start) = loose_header(&bytes).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, format!("object {id} of the store is damaged"))
        })?;
        bytes.drain(..start);

        Ok((stored, bytes))
    }

    /// How the store holds the object `id`, read from its pack entry's or its loose file's header alone.
    fn stored(&self, id: ObjectId) -> io::Result<Stored> {
        if let Some(stored) = self.packs()?.iter().find_map(|pack| pack.stored(id)) {
            return Ok(stored);
        }
        let mut start = [0; 24];
        let read = io::Read::read(&mut fs::File::open(self.path(id))?, &mut start)?;

        loose_header(&start[..read])
            .map(|(stored, _)| stored)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("object {id} of the store is damaged")))
    }

    /// The file of the object `id`.
    fn path(&self, id: ObjectId) -> PathBuf {
        let hex = id.to_string();

        self.folder.join(&hex[..2]).join(&hex[2..])
    }

    /// Does nothing while the store holds no more loose objects than Git's `gc.auto`, estimated from the one fan-out
    /// folder [`GC_AUTO_SAMPLE`] as `git gc --auto` estimates them, and no more packs than its `gc.autoPackLimit`, so an
    /// object no root reaches stays until then. Over them, deletes each loose object no tree of `roots` reaches, and each
    /// file a write left behind, and once more loose objects than `gc.auto` remain, or more packs than
    /// `gc.autoPackLimit`, packs every object the roots reach into one pack and deletes the loose objects and the other
    /// packs, as `git gc --auto` repacks, while nothing else writes to the store. Gives how many files it deleted.
    ///
    /// # Errors
    ///
    /// Returns the error of reading an object, or of listing, writing or deleting a file.
    pub fn collect(&self, roots: &[ObjectId]) -> io::Result<usize> {
        if !self.over_gc_auto()? {
            return Ok(0);
        }
        let reached = self.reached(roots)?;
        let (mut deleted, loose) = self.sweep(&reached)?;
        if loose > GC_AUTO || self.packs()?.len() > GC_AUTO_PACK_LIMIT {
            deleted += self.repack(&reached)?;
        }

        Ok(deleted)
    }

    /// Packs every object the trees of `roots` reach into one pack and deletes every other object, loose or packed, and
    /// each file a write left behind, whatever the `gc.auto` limits say, as `git gc --prune=now` does, while nothing
    /// else writes to the store.
    ///
    /// # Errors
    ///
    /// Returns the error of reading an object, or of listing, writing or deleting a file.
    pub fn keep_only(&self, roots: &[ObjectId]) -> io::Result<()> {
        self.repack(&self.reached(roots)?)?;

        Ok(())
    }

    /// Whether the store holds more loose objects than Git's `gc.auto`, as the entries of the fan-out folder
    /// [`GC_AUTO_SAMPLE`] estimate them, or more packs than its `gc.autoPackLimit`.
    fn over_gc_auto(&self) -> io::Result<bool> {
        let mut sampled = 0;
        match fs::read_dir(self.folder.join(GC_AUTO_SAMPLE)) {
            Ok(entries) => {
                for entry in entries {
                    entry?;
                    sampled += 1;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }

        Ok(sampled > GC_AUTO.div_ceil(256) || self.packs()?.len() > GC_AUTO_PACK_LIMIT)
    }

    /// Each object the trees `roots` reach, themselves included, with the chunks of each blob stored as chunks.
    fn reached(&self, roots: &[ObjectId]) -> io::Result<HashSet<ObjectId>> {
        let mut reached: HashSet<ObjectId> = roots.iter().copied().collect();
        let mut trees = roots.to_vec();
        while let Some(tree) = trees.pop() {
            for (_, kind, id) in self.read_tree(tree)?.iter() {
                if !reached.insert(id) {
                    continue;
                }
                match kind {
                    Kind::Tree => trees.push(id),
                    Kind::Blob if self.stored(id)? == Stored::Chunks => {
                        let (_, list) = self.read_any(id)?;
                        reached.extend(list.as_chunks::<32>().0.iter().map(|chunk| ObjectId(*chunk)));
                    }
                    Kind::Blob => {}
                }
            }
        }

        Ok(reached)
    }

    /// Deletes each loose object not in `reached`, each fan-out folder it empties, and each temporary file. Gives how
    /// many files it deleted, and how many loose objects remain.
    fn sweep(&self, reached: &HashSet<ObjectId>) -> io::Result<(usize, usize)> {
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((0, 0)),
            Err(error) => return Err(error),
        };
        let (mut deleted, mut loose) = (0, 0);
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(TEMPORARY_PREFIX) {
                fs::remove_file(entry.path())?;
                deleted += 1;
                continue;
            }
            if name.len() != 2 || !entry.file_type()?.is_dir() {
                continue;
            }
            let mut kept = false;
            for object in fs::read_dir(entry.path())? {
                let object = object?;
                let id = ObjectId::from_hex(&format!("{name}{}", object.file_name().to_string_lossy()));
                if id.is_some_and(|id| reached.contains(&id)) {
                    kept = true;
                    loose += 1;
                } else {
                    fs::remove_file(object.path())?;
                    deleted += 1;
                }
            }
            if !kept {
                fs::remove_dir(entry.path())?;
            }
        }

        Ok((deleted, loose))
    }

    /// Writes every object of `reached` into one new pack, then deletes the store's loose objects and its other packs.
    /// The pack is written as each object is read, as Git's `pack-objects` streams its pack, so the store never holds
    /// more than one object in memory. Gives how many files it deleted.
    fn repack(&self, reached: &HashSet<ObjectId>) -> io::Result<usize> {
        let mut ids: Vec<ObjectId> = reached.iter().copied().collect();
        ids.sort_unstable();
        let (pack_path, index_path) = self.write_pack(&ids, |id| self.read_any(id))?;
        let old: Vec<PathBuf> = self.packs()?.iter().flat_map(|pack| pack.paths.clone()).collect();
        *self.packs.write().unwrap_or_else(PoisonError::into_inner) = None;
        let mut deleted = self.sweep(&HashSet::new())?.0;
        for path in old {
            if path != pack_path && path != index_path {
                fs::remove_file(path)?;
                deleted += 1;
            }
        }

        Ok(deleted)
    }

    /// Writes the objects `ids`, in ID order, whose kind and content `object` gives, into one new pack and its index.
    /// Gives the pack's file and its index's file.
    fn write_pack(
        &self,
        ids: &[ObjectId],
        mut object: impl FnMut(ObjectId) -> io::Result<(Stored, Vec<u8>)>,
    ) -> io::Result<(PathBuf, PathBuf)> {
        let written = self.temporary();
        let mut pack = PackWriter::new(fs::File::create(&written)?);
        pack.write_all(&pack_header(ids.len()))?;
        let mut entries = Vec::with_capacity(ids.len());
        for id in ids {
            let (kind, content) = object(*id)?;
            entries.push((*id, pack.length));
            pack.write_all(&entry_header(kind, content.len()))?;
            pack.write_all(&content)?;
        }
        let trailer = pack.finish()?;

        self.install_pack(&written, &entries, trailer)
    }

    /// Renames the pack file `written`, whose trailer is `trailer`, into the store's [`PACK_FOLDER`], then writes its
    /// index of `entries`, each object's ID and the offset of its entry in ID order, under a temporary name it renames
    /// beside it, so a reader that finds the index finds the pack. Gives the pack's file and its index's file.
    fn install_pack(
        &self,
        written: &Path,
        entries: &[(ObjectId, u64)],
        trailer: [u8; 32],
    ) -> io::Result<(PathBuf, PathBuf)> {
        let mut index = Vec::with_capacity(8 + 256 * 4 + entries.len() * 40 + 64);
        index.extend_from_slice(INDEX_SIGNATURE);
        index.extend_from_slice(&PACK_VERSION.to_le_bytes());
        for first in 0..=255u8 {
            let below = entries.partition_point(|(id, _)| id.0[0] <= first);
            index.extend_from_slice(&u32::try_from(below).unwrap_or(u32::MAX).to_le_bytes());
        }
        for (id, _) in entries {
            index.extend_from_slice(&id.0);
        }
        for (_, offset) in entries {
            index.extend_from_slice(&offset.to_le_bytes());
        }
        index.extend_from_slice(&trailer);
        let checksum = *blake3::hash(&index).as_bytes();
        index.extend_from_slice(&checksum);

        let folder = self.folder.join(PACK_FOLDER);
        fs::create_dir_all(&folder)?;
        let name = format!("pack-{}", ObjectId(trailer));
        let (pack_path, index_path) = (folder.join(format!("{name}.pack")), folder.join(format!("{name}.idx")));
        fs::rename(written, &pack_path)?;
        let temporary = self.temporary();
        fs::write(&temporary, &index)?;
        fs::rename(&temporary, &index_path)?;

        Ok((pack_path, index_path))
    }
}

/// A pack's header: its signature, its version and how many objects it holds, `count`.
fn pack_header(count: usize) -> [u8; 12] {
    let mut header = [0; 12];
    header[..4].copy_from_slice(PACK_SIGNATURE);
    header[4..8].copy_from_slice(&PACK_VERSION.to_le_bytes());
    header[8..].copy_from_slice(&u32::try_from(count).unwrap_or(u32::MAX).to_le_bytes());

    header
}

/// Objects written together into one pack, as Git's object-database transaction streams one `git add`'s objects into
/// a pack.
///
/// The pack is a temporary file of the store from the batch's start: each object written through the batch that
/// neither the store nor the batch holds goes into it at once, and the batch keeps only its ID and its offset there.
/// [`Batch::finish`] puts the pack and its index in place. A batch dropped unfinished, or one that wrote no object,
/// deletes its file and leaves the store as it was.
#[derive(Debug)]
pub struct Batch<'objects> {
    objects: &'objects Objects,
    /// The pack's temporary file.
    path: PathBuf,
    /// The pack being written, or none once a write to it failed.
    pack: Mutex<Option<BatchPack>>,
}

/// The pack a [`Batch`] writes: its file, its length so far, and the offset of each object's entry in it, by ID.
#[derive(Debug)]
struct BatchPack {
    file: io::BufWriter<fs::File>,
    length: u64,
    entries: BTreeMap<ObjectId, u64>,
}

impl Objects {
    /// A batch whose objects [`Batch::finish`] puts in the store as one pack, which starts as a temporary file of the
    /// store holding a pack's header.
    ///
    /// # Errors
    ///
    /// Returns the error of creating the store's folder or the pack's file.
    pub fn batch(&self) -> io::Result<Batch<'_>> {
        fs::create_dir_all(&self.folder)?;
        let path = self.temporary();
        let mut file = io::BufWriter::new(fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path)?);
        let header = pack_header(0);
        file.write_all(&header)?;

        Ok(Batch {
            objects: self,
            path,
            pack: Mutex::new(Some(BatchPack { file, length: to_u64(header.len()), entries: BTreeMap::new() })),
        })
    }
}

impl Batch<'_> {
    /// Writes `bytes` as a blob into the batch's pack, unless the store or the batch holds that blob already, and gives
    /// its ID.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the store's packs or writing the pack's file.
    pub fn write_blob(&self, bytes: &[u8]) -> io::Result<ObjectId> {
        put_blob(bytes, |id| self.holds(id), |stored, id, content| self.write(stored, id, content))
    }

    /// Writes `tree` into the batch's pack, unless the store or the batch holds that tree already, and gives its ID.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the store's packs or writing the pack's file.
    pub fn write_tree(&self, tree: &Tree) -> io::Result<ObjectId> {
        let content = tree.encode();
        let id = object_id(&header(Stored::Tree, content.len()), &content);
        self.write(Stored::Tree, id, &content)?;

        Ok(id)
    }

    /// Whether the store or the batch holds the object `id`.
    fn holds(&self, id: ObjectId) -> io::Result<bool> {
        Ok(self.objects.holds(id)?
            || self
                .pack
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .is_some_and(|pack| pack.entries.contains_key(&id)))
    }

    /// Writes `content` as the object `id`, stored as `stored`, at the end of the batch's pack, unless the store or the
    /// batch holds it. A write that fails ends the batch's pack, so [`Batch::finish`] fails too.
    fn write(&self, stored: Stored, id: ObjectId, content: &[u8]) -> io::Result<()> {
        if self.objects.holds(id)? {
            return Ok(());
        }
        let mut guard = self.pack.lock().unwrap_or_else(PoisonError::into_inner);
        let pack = guard.as_mut().ok_or_else(failed_batch)?;
        if pack.entries.contains_key(&id) {
            return Ok(());
        }
        let entry = entry_header(stored, content.len());
        if let Err(error) = pack.file.write_all(&entry).and_then(|()| pack.file.write_all(content)) {
            *guard = None;
            return Err(error);
        }
        pack.entries.insert(id, pack.length);
        pack.length += to_u64(entry.len() + content.len());

        Ok(())
    }

    /// Writes the count of the pack's objects into its header and its trailer, the hash of every byte before it, at its
    /// end, as Git fixes a streamed pack's header up, and puts the pack and its index in the store, which every later
    /// read of the store finds. A batch of fewer objects than [`UNPACK_LIMIT`] writes each one loose instead, and a batch
    /// that wrote no object deletes its file and writes nothing.
    ///
    /// # Errors
    ///
    /// Returns the error of an earlier write of the batch, or of writing, reading or renaming the pack's files.
    pub fn finish(self) -> io::Result<()> {
        let pack = self.pack.lock().unwrap_or_else(PoisonError::into_inner).take().ok_or_else(failed_batch)?;
        let mut file = pack.file.into_inner().map_err(io::IntoInnerError::into_error)?;
        if pack.entries.len() < UNPACK_LIMIT {
            drop(file);
            let written = fs::read(&self.path)?;
            for (id, offset) in pack.entries {
                let entry = written.get(usize::try_from(offset).unwrap_or(usize::MAX)..).ok_or_else(failed_batch)?;
                let (stored, size, start) = parse_entry_header(entry).ok_or_else(failed_batch)?;
                let content =
                    entry.get(start..start + usize::try_from(size).unwrap_or(usize::MAX)).ok_or_else(failed_batch)?;
                self.objects.write(stored, id, content)?;
            }
            return fs::remove_file(&self.path);
        }
        file.seek(io::SeekFrom::Start(0))?;
        file.write_all(&pack_header(pack.entries.len()))?;
        file.seek(io::SeekFrom::Start(0))?;
        let mut hasher = blake3::Hasher::new();
        io::copy(&mut file, &mut hasher)?;
        let trailer = *hasher.finalize().as_bytes();
        file.write_all(&trailer)?;
        drop(file);
        let entries: Vec<(ObjectId, u64)> = pack.entries.into_iter().collect();
        self.objects.install_pack(&self.path, &entries, trailer)?;
        *self.objects.packs.write().unwrap_or_else(PoisonError::into_inner) = None;

        Ok(())
    }
}

impl Drop for Batch<'_> {
    /// Deletes the pack's temporary file, unless [`Batch::finish`] renamed it into the store or deleted it already.
    fn drop(&mut self) {
        drop(fs::remove_file(&self.path));
    }
}

/// The error of a batch one of whose writes failed.
fn failed_batch() -> io::Error {
    io::Error::other("an earlier write of the batch failed, so its pack is incomplete")
}

/// The ID of the object whose header is `header` and whose content is `content`.
fn object_id(header: &[u8], content: &[u8]) -> ObjectId {
    let mut hasher = blake3::Hasher::new();
    hasher.update(header);
    hasher.update(content);

    ObjectId(*hasher.finalize().as_bytes())
}

/// A pack's file as [`Objects::write_pack`] writes it: each byte goes to the file and into the hash of the pack's
/// trailer, and the length so far is the offset of the next entry.
struct PackWriter {
    file: io::BufWriter<fs::File>,
    hasher: blake3::Hasher,
    length: u64,
}

impl PackWriter {
    fn new(file: fs::File) -> Self {
        Self { file: io::BufWriter::new(file), hasher: blake3::Hasher::new(), length: 0 }
    }

    /// Writes `bytes`.
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)?;
        self.hasher.update(bytes);
        self.length += to_u64(bytes.len());

        Ok(())
    }

    /// Ends the pack with its trailer, the hash of every byte before it, and gives the trailer.
    fn finish(mut self) -> io::Result<[u8; 32]> {
        let trailer = *self.hasher.finalize().as_bytes();
        self.file.write_all(&trailer)?;
        self.file.flush()?;

        Ok(trailer)
    }
}

/// An object's header: the word of its `kind`, a space, the `length` of its content and a NUL byte.
fn header(stored: Stored, length: usize) -> Vec<u8> {
    let mut header = stored.word().to_vec();
    header.push(b' ');
    header.extend_from_slice(length.to_string().as_bytes());
    header.push(0);

    header
}

/// How a loose object whose file starts with `bytes` is stored, and where its content starts after its header.
fn loose_header(bytes: &[u8]) -> Option<(Stored, usize)> {
    let space = bytes.iter().position(|byte| *byte == b' ')?;
    let end = bytes.iter().position(|byte| *byte == 0)?;

    Some((Stored::of_word(&bytes[..space])?, end + 1))
}

/// The object the ref file at `path` names, as a file of `.git/refs` names a commit, or none when the file is missing
/// or names none.
#[must_use]
pub fn read_ref(path: &Path) -> Option<ObjectId> {
    ObjectId::from_hex(fs::read_to_string(path).ok()?.trim_end())
}

/// Points the ref file at `path` at `id`, by renaming a file written beside it over it, so a reader finds the ID it named
/// or `id`.
///
/// # Errors
///
/// Returns the error of writing or renaming the file.
pub fn write_ref(path: &Path, id: ObjectId) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".lock");
    fs::write(&temporary, format!("{id}\n"))?;

    fs::rename(&temporary, path)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_blob_is_stored_once_under_its_hash_and_reads_back() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));

        let first = objects.write_blob(b"bytes").unwrap();
        let second = objects.write_blob(b"bytes").unwrap();

        assert_eq!(first, second);
        assert_ne!(first, objects.write_blob(b"other bytes").unwrap());
        assert_eq!(objects.read_blob(first).unwrap(), b"bytes");
        objects.read_tree(first).unwrap_err();
    }

    #[test]
    fn a_tree_names_its_objects_in_name_order_and_reads_back() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let blob = objects.write_blob(b"bytes").unwrap();
        let mut inner = Tree::new();
        inner.insert("leaf", Kind::Blob, blob);
        let inner_id = objects.write_tree(&inner).unwrap();
        let mut tree = Tree::new();
        tree.insert("b", Kind::Blob, blob);
        tree.insert("a", Kind::Tree, inner_id);

        let id = objects.write_tree(&tree).unwrap();

        let read = objects.read_tree(id).unwrap();
        assert_eq!(read, tree);
        assert_eq!(read.iter().map(|(name, ..)| name.to_vec()).collect::<Vec<_>>(), [b"a".to_vec(), b"b".to_vec()]);
        assert_eq!(read.get(b"a"), Some((Kind::Tree, inner_id)));
    }

    #[test]
    fn a_collection_under_git_s_gc_auto_reads_no_tree_and_deletes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let kept = objects.write_blob(b"kept").unwrap();
        let gone = objects.write_blob(b"gone").unwrap();
        let mut root = Tree::new();
        root.insert("kept", Kind::Blob, kept);
        let root_id = objects.write_tree(&root).unwrap();
        fs::remove_file(objects.path(root_id)).unwrap();
        let temporary = objects.folder().join(format!("{TEMPORARY_PREFIX}1_1"));
        fs::write(&temporary, b"left").unwrap();

        let deleted = objects.collect(&[root_id]).unwrap();

        assert_eq!(deleted, 0);
        for id in [kept, gone] {
            objects.read_blob(id).unwrap();
        }
        assert!(temporary.exists());
    }

    #[test]
    fn a_collection_packs_the_reached_objects_once_the_loose_ones_outnumber_git_s_gc_auto() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let mut tree = Tree::new();
        let mut number = 0;
        let sampled = || fs::read_dir(objects.folder().join(GC_AUTO_SAMPLE)).map_or(0, Iterator::count);
        while number <= GC_AUTO || sampled() <= GC_AUTO.div_ceil(256) {
            tree.insert(number.to_string(), Kind::Blob, objects.write_blob(number.to_string().as_bytes()).unwrap());
            number += 1;
        }
        let root = objects.write_tree(&tree).unwrap();
        let gone = objects.write_blob(b"gone").unwrap();
        fs::write(objects.folder().join(format!("{TEMPORARY_PREFIX}1_1")), b"left").unwrap();

        objects.collect(&[root]).unwrap();

        let files: Vec<PathBuf> = fs::read_dir(objects.folder()).unwrap().map(|entry| entry.unwrap().path()).collect();
        assert_eq!(files, [objects.folder().join(PACK_FOLDER)]);
        assert_eq!(fs::read_dir(objects.folder().join(PACK_FOLDER)).unwrap().count(), 2);
        let reopened = Objects::at(objects.folder());
        assert_eq!(reopened.read_tree(root).unwrap(), tree);
        for (name, _, id) in tree.iter() {
            assert_eq!(reopened.read_blob(id).unwrap(), name);
        }
        reopened.read_blob(gone).unwrap_err();
        assert_eq!(reopened.write_blob(b"7").unwrap(), tree.get(b"7").unwrap().1);
        assert_eq!(fs::read_dir(objects.folder()).unwrap().count(), 1);
    }

    #[test]
    fn a_batch_writes_its_objects_as_one_pack_that_reads_back() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let batch = objects.batch().unwrap();
        let mut tree = Tree::new();
        for number in 0..UNPACK_LIMIT {
            let name = format!("file {number}");
            tree.insert(name.clone(), Kind::Blob, batch.write_blob(name.as_bytes()).unwrap());
        }
        let root = batch.write_tree(&tree).unwrap();

        batch.finish().unwrap();

        let files: Vec<PathBuf> = fs::read_dir(objects.folder()).unwrap().map(|entry| entry.unwrap().path()).collect();
        assert_eq!(files, [objects.folder().join(PACK_FOLDER)]);
        let mut pack: Vec<String> = fs::read_dir(objects.folder().join(PACK_FOLDER))
            .unwrap()
            .map(|entry| entry.unwrap().path().extension().unwrap().to_string_lossy().into_owned())
            .collect();
        pack.sort_unstable();
        assert_eq!(pack, ["idx", "pack"]);
        for store in [&objects, &Objects::at(objects.folder())] {
            assert_eq!(store.read_tree(root).unwrap(), tree);
            for (name, _, id) in tree.iter() {
                assert_eq!(store.read_blob(id).unwrap(), name);
            }
        }
    }

    #[test]
    fn a_batch_skips_the_objects_the_store_holds() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let held = objects.write_blob(b"held").unwrap();
        let only_loose = || {
            let mut files: Vec<PathBuf> =
                fs::read_dir(objects.folder()).unwrap().map(|entry| entry.unwrap().path()).collect();
            files.sort_unstable();
            files
        };
        let before = only_loose();
        let batch = objects.batch().unwrap();
        assert_eq!(batch.write_blob(b"held").unwrap(), held);
        batch.finish().unwrap();
        assert_eq!(only_loose(), before);
        let dropped = objects.batch().unwrap();
        dropped.write_blob(b"dropped").unwrap();
        drop(dropped);
        assert_eq!(only_loose(), before);

        let batch = objects.batch().unwrap();
        batch.write_blob(b"held").unwrap();
        let new = batch.write_blob(b"new").unwrap();
        assert_eq!(batch.write_blob(b"new").unwrap(), new);
        let mut fresh: Vec<ObjectId> =
            (0..UNPACK_LIMIT).map(|number| batch.write_blob(format!("fresh {number}").as_bytes()).unwrap()).collect();
        batch.finish().unwrap();

        fresh.push(new);
        fresh.sort_unstable();
        let packs = Objects::at(objects.folder()).packs().unwrap();
        let packed: Vec<Vec<ObjectId>> =
            packs.iter().map(|pack| pack.entries.iter().map(|(id, _)| *id).collect()).collect();
        assert_eq!(packed, [fresh]);
        assert_eq!(objects.read_blob(held).unwrap(), b"held");
        assert_eq!(objects.read_blob(new).unwrap(), b"new");
    }

    #[test]
    fn a_read_searches_the_larger_pack_first_whatever_order_or_time_the_folder_lists_them() {
        use std::time::Duration;
        use std::time::SystemTime;

        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        for size in 1..=4 {
            let batch = objects.batch().unwrap();
            for number in 0..UNPACK_LIMIT + size {
                batch.write_blob(format!("{size} {number}").as_bytes()).unwrap();
            }
            batch.finish().unwrap();
        }
        let indexes: Vec<(usize, PathBuf)> = fs::read_dir(objects.folder().join(PACK_FOLDER))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "idx"))
            .map(|path| (Pack::open(&path).unwrap().entries.len(), path))
            .collect();

        for newest_is_largest in [false, true] {
            for (size, path) in &indexes {
                let size = *size - UNPACK_LIMIT;
                let age = if newest_is_largest { size } else { 5 - size };
                let file = fs::OpenOptions::new().write(true).open(path).unwrap();
                file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000 * age as u64)).unwrap();
            }

            let listed = Objects::at(objects.folder()).packs().unwrap();

            let sizes: Vec<usize> = listed.iter().map(|pack| pack.entries.len() - UNPACK_LIMIT).collect();
            assert_eq!(sizes, [4, 3, 2, 1]);
        }
    }

    #[test]
    fn a_collection_packs_the_reached_objects_into_one_once_the_packs_outnumber_git_s_gc_auto_pack_limit() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let pack = |number: usize| {
            let batch = objects.batch().unwrap();
            let mut tree = Tree::new();
            tree.insert("number", Kind::Blob, batch.write_blob(number.to_string().as_bytes()).unwrap());
            for filler in 0..UNPACK_LIMIT {
                batch.write_blob(format!("{number} {filler}").as_bytes()).unwrap();
            }
            let root = batch.write_tree(&tree).unwrap();
            batch.finish().unwrap();

            root
        };
        let pack_files = || fs::read_dir(objects.folder().join(PACK_FOLDER)).unwrap().count();
        let mut roots: Vec<ObjectId> = (0..GC_AUTO_PACK_LIMIT).map(pack).collect();
        objects.collect(&roots).unwrap();
        assert_eq!(pack_files(), 2 * GC_AUTO_PACK_LIMIT);

        roots.push(pack(GC_AUTO_PACK_LIMIT));
        let last = roots[GC_AUTO_PACK_LIMIT];
        objects.collect(&[last]).unwrap();

        assert_eq!(pack_files(), 2);
        let reopened = Objects::at(objects.folder());
        let (_, id) = reopened.read_tree(last).unwrap().get(b"number").unwrap();
        assert_eq!(reopened.read_blob(id).unwrap(), GC_AUTO_PACK_LIMIT.to_string().as_bytes());
        reopened.read_tree(roots[0]).unwrap_err();
    }

    /// `length` bytes that repeat no run of 64, so no two chunks of them are one blob.
    fn varied(length: usize) -> Vec<u8> {
        std::iter::successors(Some(1u64), |state| {
            Some(state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407))
        })
        .skip(1)
        .take(length)
        .map(|state| (state >> 56) as u8)
        .collect()
    }

    /// The bytes of every file under `folder`.
    fn bytes_under(folder: &Path) -> u64 {
        fs::read_dir(folder).map_or(0, |entries| {
            entries
                .map(|entry| entry.unwrap())
                .map(|entry| {
                    if entry.file_type().unwrap().is_dir() {
                        bytes_under(&entry.path())
                    } else {
                        entry.metadata().unwrap().len()
                    }
                })
                .sum()
        })
    }

    #[test]
    fn a_batch_of_fewer_objects_than_git_s_unpack_limit_writes_them_loose() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let batch = objects.batch().unwrap();
        let blob = batch.write_blob(b"one file").unwrap();
        let mut tree = Tree::new();
        tree.insert("file", Kind::Blob, blob);
        let root = batch.write_tree(&tree).unwrap();

        batch.finish().unwrap();

        assert!(!objects.folder().join(PACK_FOLDER).exists());
        let reopened = Objects::at(objects.folder());
        assert_eq!(reopened.read_tree(root).unwrap(), tree);
        assert_eq!(reopened.read_blob(blob).unwrap(), b"one file");
    }

    #[test]
    fn a_large_blob_written_again_with_one_change_adds_about_the_chunk_that_holds_it() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let first = varied(1 << 20);
        let mut second = first.clone();
        second[600_000..600_008].copy_from_slice(b"changed!");
        let first_id = objects.write_blob(&first).unwrap();
        let before = bytes_under(objects.folder());

        let batch = objects.batch().unwrap();
        let second_id = batch.write_blob(&second).unwrap();
        batch.finish().unwrap();

        let added = bytes_under(objects.folder()) - before;
        assert!(added < 2 * CHUNK as u64, "a one-place change added {added} bytes");
        assert_eq!(second_id, ObjectId::of_blob(&second));
        let reopened = Objects::at(objects.folder());
        assert_eq!(reopened.read_blob(first_id).unwrap(), first);
        assert_eq!(reopened.read_blob(second_id).unwrap(), second);
        reopened.read_tree(second_id).unwrap_err();
    }

    #[test]
    fn a_collection_keeps_the_chunks_of_each_large_blob_a_root_reaches_and_deletes_the_others() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let kept = varied(300_000);
        let gone: Vec<u8> = kept.iter().rev().copied().collect();
        let mut tree = Tree::new();
        tree.insert("kept", Kind::Blob, objects.write_blob(&kept).unwrap());
        let root = objects.write_tree(&tree).unwrap();
        objects.write_blob(&gone).unwrap();
        let both = bytes_under(objects.folder());

        objects.keep_only(&[root]).unwrap();

        assert!(bytes_under(objects.folder()) < both * 2 / 3);
        let reopened = Objects::at(objects.folder());
        let (_, id) = reopened.read_tree(root).unwrap().get(b"kept").unwrap();
        assert_eq!(reopened.read_blob(id).unwrap(), kept);
        reopened.read_blob(ObjectId::of_blob(&gone)).unwrap_err();
    }

    #[test]
    fn a_ref_names_the_object_it_was_last_pointed_at() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let path = folder.path().join("analysis");
        let first = objects.write_blob(b"first").unwrap();
        let second = objects.write_blob(b"second").unwrap();

        assert_eq!(read_ref(&path), None);
        write_ref(&path, first).unwrap();
        write_ref(&path, second).unwrap();

        assert_eq!(read_ref(&path), Some(second));
        assert_eq!(ObjectId::from_hex(&second.to_string()), Some(second));
    }
}
