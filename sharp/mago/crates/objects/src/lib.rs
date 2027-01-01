//! A content-addressed store of objects, as Git's object database keeps them: each object is a blob of bytes, or a tree
//! that names blobs and trees, stored once, under the hash of its kind and bytes. A tree whose few entries change is
//! written again as a new tree beside the objects it keeps, so a store writes only what changed. A ref file names a
//! root tree, and [`Objects::collect`] deletes each loose object no root reaches, as `git prune` does, and packs the
//! objects the roots reach into one file once the loose ones or the packs are many, as `git gc --auto` does, so a reader
//! opens one pack in place of a file for each object. A [`Batch`] writes every object it adds as one pack, as Git's
//! object-database transaction writes every object of one `git add`, so a writer of many objects makes two files.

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
use std::time::SystemTime;

use memmap2::Mmap;

mod error;

pub use error::Operation;
pub use error::OperationError;
pub use error::at;
pub use error::operation_error;

/// The start of the name of a file [`Objects`] writes before it renames it to its object's name.
const TEMPORARY_PREFIX: &str = "tmp_obj_";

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
    /// before any store holds it.
    #[must_use]
    pub fn of_blob(bytes: &[u8]) -> Self {
        object_id(&header(Kind::Blob, bytes.len()), bytes)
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
    /// The word an object's header names its kind by, as Git's does.
    fn word(self) -> &'static [u8] {
        match self {
            Kind::Blob => b"blob",
            Kind::Tree => b"tree",
        }
    }

    /// The mode a tree's entry names an object of this kind by, as Git's trees do.
    fn mode(self) -> &'static [u8] {
        match self {
            Kind::Blob => b"100644",
            Kind::Tree => b"40000",
        }
    }
}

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

/// How many packs a store holds before [`Objects::collect`] packs them into one. Each run that reads the store opens the
/// index of every pack, so it is far below the 50 of Git's `gc.autoPackLimit`.
const GC_AUTO_PACK_LIMIT: usize = 8;

/// A number no other writer of this process marks packs by.
fn next_freshening() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);

    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The folder of a store that holds its packs, as `.git/objects/pack` does.
const PACK_FOLDER: &str = "pack";

/// The bytes that start a pack, as they start Git's.
const PACK_SIGNATURE: &[u8; 4] = b"PACK";

/// The bytes that start a pack's index, as they start Git's version 2 index.
const INDEX_SIGNATURE: &[u8; 4] = b"\xfftOc";

/// Where a pack's index holds its first ID, after its signature, its version and its fan-out table.
const INDEX_IDS: usize = 8 + 256 * 4;

/// The version of a pack and of its index, as Git's.
const PACK_VERSION: u32 = 2;

/// A pack of a store, as Git's packfile holds a store's objects in one file, with an index of where each one starts.
///
/// It is Git's format without its compression and its deltas, with 32-byte BLAKE3 IDs, 64-bit offsets, and its numbers
/// little-endian, as the compiled files' headers keep theirs. The pack's file and its index's are mapped once it opens,
/// as Git maps both, so opening a pack costs the same however many objects it holds, and a read copies an object's content
/// from the mapping with no call to the system.
#[derive(Debug)]
struct Pack {
    /// The pack's file, mapped.
    map: Mmap,
    /// The pack's index, mapped: after its header and fan-out table, the ID of each object the pack holds, in ID order,
    /// then the offset of each one's entry in the pack, in the same order.
    index: Mmap,
    /// How many objects the pack holds.
    count: usize,
    /// The pack's file and its index's file.
    paths: [PathBuf; 2],
    /// The [`freshening`] that last marked the pack's file as found, zero while none has.
    freshened: AtomicU64,
}

impl Pack {
    /// The pack whose index is the file at `index`, beside the pack of the same name.
    fn open(index: &Path) -> io::Result<Self> {
        Self::read_index(index).map_err(at(Operation::ReadFile, index))
    }

    /// The pack whose index is the file at `index`, whose errors name no path but a pack file's.
    fn read_index(index: &Path) -> io::Result<Self> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, format!("{} is no index", index.display()));
        // SAFETY: a pack's index, as its pack, is never written or truncated once it is in the store's pack folder.
        let bytes = unsafe { Mmap::map(&fs::File::open(index)?)? };
        let version = PACK_VERSION.to_le_bytes();
        if bytes.get(..4) != Some(INDEX_SIGNATURE.as_slice()) || bytes.get(4..8) != Some(version.as_slice()) {
            return Err(invalid());
        }
        let count = usize::try_from(read_u32(&bytes, 8 + 255 * 4).ok_or_else(invalid)?).map_err(|_| invalid())?;
        if bytes.len() < INDEX_IDS + count * (32 + 8) {
            return Err(invalid());
        }
        let pack = index.with_extension("pack");
        let file = fs::File::open(&pack).map_err(at(Operation::ReadFile, &pack))?;
        // SAFETY: a pack's file is never written or truncated once it is in the store's pack folder: a batch and a repack
        // each write a new file and rename it in, and a repack's delete of an old one leaves its mapping readable.
        let map = unsafe { Mmap::map(&file).map_err(at(Operation::ReadFile, &pack))? };

        Ok(Self { map, index: bytes, count, paths: [pack, index.to_path_buf()], freshened: AtomicU64::new(0) })
    }

    /// The ID of each object the pack holds, in ID order.
    fn ids(&self) -> &[[u8; 32]] {
        self.index[INDEX_IDS..INDEX_IDS + self.count * 32].as_chunks().0
    }

    /// The place of the object `id` among [`Self::ids`], when the pack holds it.
    fn find(&self, id: ObjectId) -> Option<usize> {
        self.ids().binary_search(&id.0).ok()
    }

    /// The kind and content of the object `id`, when the pack holds it.
    fn read(&self, id: ObjectId) -> io::Result<Option<(Kind, Vec<u8>)>> {
        self.read_entry(id).map_err(at(Operation::ReadFile, &self.paths[0]))
    }

    fn read_entry(&self, id: ObjectId) -> io::Result<Option<(Kind, Vec<u8>)>> {
        let Some(found) = self.find(id) else {
            return Ok(None);
        };
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, format!("object {id} of a pack is damaged"));
        let offsets = self.index[INDEX_IDS + self.count * 32..].as_chunks::<8>().0;
        let offset = usize::try_from(u64::from_le_bytes(offsets[found])).map_err(|_| invalid())?;
        let entry = self.map.get(offset..).ok_or_else(invalid)?;
        let (kind, size, header_length) = parse_entry_header(entry).ok_or_else(invalid)?;
        let size = usize::try_from(size).map_err(|_| invalid())?;
        let content = entry.get(header_length..header_length + size).ok_or_else(invalid)?;

        Ok(Some((kind, content.to_vec())))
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
fn entry_header(kind: Kind, size: usize) -> Vec<u8> {
    let number: u8 = match kind {
        Kind::Tree => 2,
        Kind::Blob => 3,
    };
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
fn parse_entry_header(bytes: &[u8]) -> Option<(Kind, u64, usize)> {
    let first = *bytes.first()?;
    let kind = match (first >> 4) & 0x07 {
        2 => Kind::Tree,
        3 => Kind::Blob,
        _ => return None,
    };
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

/// The folder beside a store's folder that holds what its runs keep, and in it the folder that holds one file for each
/// run that reads or writes the store now.
const LIVE_FOLDER: &str = "runs/live";

/// What a run that restores nothing writes in its live file, in place of a base.
const NO_BASE: &str = "-\n";

/// A run that reads or writes a store now, as [`Objects::live`] starts one.
///
/// Its file is in [`LIVE_FOLDER`], under a shared lock for as long as the run holds it, and the run's end deletes it. A
/// collection spares what was written since the oldest such run started and the trees each one names as its base.
#[derive(Debug)]
pub struct Live {
    file: fs::File,
    path: PathBuf,
}

impl Live {
    /// Names the trees the run restores from, none for a run that starts from nothing, once it has read which they are.
    /// Until then a collection deletes nothing.
    ///
    /// # Errors
    ///
    /// Returns the error of writing the run's file.
    pub fn base(&mut self, trees: &[ObjectId]) -> io::Result<()> {
        let mut named: String = trees.iter().flat_map(|tree| [tree.to_string(), "\n".to_owned()]).collect();
        if named.is_empty() {
            named.push_str(NO_BASE);
        }

        self.file.write_all(named.as_bytes()).map_err(at(Operation::WriteFile, &self.path))
    }
}

impl Drop for Live {
    /// Deletes the run's file. One it can't delete holds no lock once the run ends, so a later collection deletes it.
    fn drop(&mut self) {
        drop(fs::remove_file(&self.path));
    }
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
        self.write(Kind::Blob, bytes)
    }

    /// Writes `tree`, unless the store holds that tree already, and gives its ID.
    ///
    /// # Errors
    ///
    /// Returns the error of writing the object's file.
    pub fn write_tree(&self, tree: &Tree) -> io::Result<ObjectId> {
        self.write(Kind::Tree, &tree.encode())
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
        let folder = self.folder.join(PACK_FOLDER);
        match fs::read_dir(&folder) {
            Ok(entries) => {
                for entry in entries {
                    let path = entry.map_err(at(Operation::WalkFolder, &folder))?.path();
                    if path.extension().is_some_and(|extension| extension == "idx") {
                        match Pack::open(&path) {
                            Ok(pack) => loaded.push(pack),
                            // As Git does, a store reads on without a pack whose index is damaged, or whose file another
                            // collection deleted, so what only that pack held is missing and a run makes it again.
                            Err(error)
                                if matches!(error.kind(), io::ErrorKind::InvalidData | io::ErrorKind::NotFound) => {}
                            Err(error) => return Err(error),
                        }
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(at(Operation::OpenFolder, &folder)(error)),
        }
        loaded.sort_by_key(|pack| (std::cmp::Reverse(pack.count), pack.paths[1].clone()));
        let loaded: Arc<[Pack]> = loaded.into();
        *packs = Some(Arc::clone(&loaded));

        Ok(loaded)
    }

    /// Writes `content` as an object of `kind`, unless the store holds it, and gives its ID: its header, the kind's
    /// word, a space, the content's length and a NUL byte, then the content, written into a file of its own that is then
    /// renamed to the object's name, so a reader finds the whole object or none.
    fn write(&self, kind: Kind, content: &[u8]) -> io::Result<ObjectId> {
        let header = header(kind, content.len());
        let id = object_id(&header, content);
        if self.holds(id, next_freshening())? {
            return Ok(id);
        }
        let path = self.path(id);
        let folder = path.parent().unwrap_or(&self.folder);
        fs::create_dir_all(folder).map_err(at(Operation::CreateFolder, folder))?;
        let (mut file, temporary) = temporary_in(&self.folder, TEMPORARY_PREFIX)?;
        file.write_all(&header).and_then(|()| file.write_all(content)).map_err(at(Operation::WriteFile, &temporary))?;
        drop(file);
        fs::rename(&temporary, &path).map_err(at(Operation::RenameFile, &temporary))?;

        Ok(id)
    }

    /// Whether a pack of the store or a loose file holds the object `id`, whose file it then marks as found now, as Git
    /// freshens an object a write finds, so a collection that started before spares it. A pack the writer's `freshening`
    /// marked is marked already, as Git marks each pack once.
    fn holds(&self, id: ObjectId, freshening: u64) -> io::Result<bool> {
        for pack in self.packs()?.iter() {
            if pack.find(id).is_some() {
                if pack.freshened.load(Ordering::Relaxed) == freshening {
                    return Ok(true);
                }
                if freshen(&pack.paths[0])? {
                    pack.freshened.store(freshening, Ordering::Relaxed);

                    return Ok(true);
                }
            }
        }

        freshen(&self.path(id))
    }

    /// The content of the object `id`, of `kind`, from a pack that holds it, as Git looks in its packs first, or else
    /// from its loose file.
    fn read(&self, kind: Kind, id: ObjectId) -> io::Result<Vec<u8>> {
        let no_kind = || io::Error::new(io::ErrorKind::InvalidData, format!("object {id} of the store is no {kind:?}"));
        let packed = || -> io::Result<Option<(Kind, Vec<u8>)>> {
            for pack in self.packs()?.iter() {
                if let Some(found) = pack.read(id)? {
                    return Ok(Some(found));
                }
            }

            Ok(None)
        };
        let of_kind = |(found, content)| if found == kind { Ok(content) } else { Err(no_kind()) };
        if let Some(found) = packed()? {
            return of_kind(found);
        }
        let path = self.path(id);
        let mut bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            // Another process may have packed the object since this one listed the packs, as Git lists them again.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                *self.packs.write().unwrap_or_else(PoisonError::into_inner) = None;

                return match packed()? {
                    Some(found) => of_kind(found),
                    None => Err(at(Operation::ReadFile, &path)(error)),
                };
            }
            Err(error) => return Err(at(Operation::ReadFile, &path)(error)),
        };
        let end = bytes.iter().position(|byte| *byte == 0);
        match end {
            Some(end) if bytes[..end] == header(kind, bytes.len() - end - 1)[..end] => {
                bytes.drain(..=end);

                Ok(bytes)
            }
            _ => Err(no_kind()),
        }
    }

    /// The kind and content of the object `id`, a blob or a tree.
    fn read_any(&self, id: ObjectId) -> io::Result<(Kind, Vec<u8>)> {
        match self.read(Kind::Blob, id) {
            Ok(content) => Ok((Kind::Blob, content)),
            Err(error) if error.kind() == io::ErrorKind::InvalidData => Ok((Kind::Tree, self.read(Kind::Tree, id)?)),
            Err(error) => Err(error),
        }
    }

    /// The file of the object `id`.
    fn path(&self, id: ObjectId) -> PathBuf {
        let hex = id.to_string();

        self.folder.join(&hex[..2]).join(&hex[2..])
    }

    /// The store's [`LIVE_FOLDER`].
    fn live_folder(&self) -> PathBuf {
        self.folder.with_file_name(LIVE_FOLDER)
    }

    /// Starts a run, which holds what it returns until it has published what it writes. It starts before the run reads
    /// which trees it restores from.
    ///
    /// # Errors
    ///
    /// Returns the error of creating, locking or renaming the run's file.
    pub fn live(&self) -> io::Result<Live> {
        let folder = self.live_folder();
        fs::create_dir_all(&folder).map_err(at(Operation::CreateFolder, &folder))?;
        fs::create_dir_all(&self.folder).map_err(at(Operation::CreateFolder, &self.folder))?;
        // Locked before a collection can find it, so none takes it for a run that ended.
        let (file, temporary) = temporary_in(&self.folder, TEMPORARY_PREFIX)?;
        file.lock_shared().map_err(at(Operation::WriteFile, &temporary))?;
        let path = folder.join(temporary.file_name().unwrap_or_default());
        fs::rename(&temporary, &path).map_err(at(Operation::RenameFile, &temporary))?;

        Ok(Live { file, path })
    }

    /// `before`, or the start of the oldest run that is [`Self::live`] when that is earlier, so what was written since
    /// may be that run's. None while one of them has not named its base.
    ///
    /// # Errors
    ///
    /// Returns the error of listing or reading the runs' files.
    pub fn spared_since(&self, before: SystemTime) -> io::Result<Option<SystemTime>> {
        Ok(self.live_runs(before)?.map(|(_, before)| before))
    }

    /// The base trees of the runs that hold their file now, and `before`, or the start of the oldest of those runs when
    /// that is earlier. None while one of them has not named its base. Deletes the file of each run that ended. It takes
    /// each lock with `try_lock`, so it never waits.
    fn live_runs(&self, mut before: SystemTime) -> io::Result<Option<(Vec<ObjectId>, SystemTime)>> {
        let folder = self.live_folder();
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Some((Vec::new(), before))),
            Err(error) => return Err(at(Operation::OpenFolder, &folder)(error)),
        };
        let mut bases = Vec::new();
        for entry in entries {
            let path = entry.map_err(at(Operation::WalkFolder, &folder))?.path();
            let file = match fs::File::open(&path) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(at(Operation::ReadFile, &path)(error)),
            };
            if file.try_lock().is_ok() {
                remove_unless_gone(&path)?;
                continue;
            }
            let named = io::read_to_string(&file).map_err(at(Operation::ReadFile, &path))?;
            if !named.ends_with('\n') {
                return Ok(None);
            }
            bases.extend(named.lines().filter_map(ObjectId::from_hex));
            // The run started when its file was created, or, where the filesystem keeps no creation time, no later than
            // the write that named its base.
            let started = file
                .metadata()
                .and_then(|metadata| metadata.created().or_else(|_| metadata.modified()))
                .map_err(at(Operation::ReadFile, &path))?;
            before = before.min(started);
        }

        Ok(Some((bases, before)))
    }

    /// The moment a collection starts, by the clock of the store's filesystem: it spares each file written from then on,
    /// so a run that writes beside it loses nothing. The caller takes it before it reads the collection's roots.
    ///
    /// # Errors
    ///
    /// Returns the error of creating the store's folder or a file in it.
    pub fn moment(&self) -> io::Result<SystemTime> {
        fs::create_dir_all(&self.folder).map_err(at(Operation::CreateFolder, &self.folder))?;
        let (file, path) = temporary_in(&self.folder, TEMPORARY_PREFIX)?;
        let moment =
            file.metadata().and_then(|metadata| metadata.modified()).map_err(at(Operation::ReadFile, &path))?;
        drop(file);
        remove_unless_gone(&path)?;

        Ok(moment)
    }

    /// Does nothing while the store holds no more loose objects than Git's `gc.auto`, estimated from the one fan-out
    /// folder [`GC_AUTO_SAMPLE`] as `git gc --auto` estimates them, and no more packs than its `gc.autoPackLimit`, so an
    /// object no root reaches stays until then. Over them, deletes each loose object no tree of `roots` reaches, and each
    /// file a write left behind, and once more loose objects than `gc.auto` remain, or more packs than
    /// `gc.autoPackLimit`, packs every object the roots reach into one pack and deletes the loose objects and the other
    /// packs, as `git gc --auto` repacks. It deletes no file written since `before`, its [`Self::moment`], as
    /// `git gc --prune` spares what is newer than its cutoff. It also spares what was written since the oldest run that
    /// is [`Self::live`] started, and what that run's base reaches. A root the store never held reaches nothing, as a ref
    /// an earlier release left may name one. Gives how many files it deleted.
    ///
    /// # Errors
    ///
    /// Returns the error of reading an object, or of listing, writing or deleting a file.
    pub fn collect(&self, roots: &[ObjectId], before: SystemTime) -> io::Result<usize> {
        if !self.over_gc_auto()? {
            return Ok(0);
        }
        let Some((bases, before)) = self.live_runs(before)? else {
            return Ok(0);
        };
        let mut held = [roots, &bases].concat();
        held.retain(|root| self.read_tree(*root).is_ok());
        let reached = self.reached(&held)?;
        let (mut deleted, loose) = self.sweep(&reached, Some(before))?;
        if loose > GC_AUTO || self.packs()?.len() > GC_AUTO_PACK_LIMIT {
            deleted += self.repack(&reached, Some(before))?;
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
        self.repack(&self.reached(roots)?, None)?;

        Ok(())
    }

    /// Whether the store holds more loose objects than Git's `gc.auto`, as the entries of the fan-out folder
    /// [`GC_AUTO_SAMPLE`] estimate them, or more packs than its `gc.autoPackLimit`.
    fn over_gc_auto(&self) -> io::Result<bool> {
        let mut sampled = 0;
        let sample = self.folder.join(GC_AUTO_SAMPLE);
        match fs::read_dir(&sample) {
            Ok(entries) => {
                for entry in entries {
                    entry.map_err(at(Operation::WalkFolder, &sample))?;
                    sampled += 1;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(at(Operation::OpenFolder, &sample)(error)),
        }

        Ok(sampled > GC_AUTO.div_ceil(256) || self.packs()?.len() > GC_AUTO_PACK_LIMIT)
    }

    /// Each object the trees `roots` reach, themselves included.
    fn reached(&self, roots: &[ObjectId]) -> io::Result<HashSet<ObjectId>> {
        let mut reached: HashSet<ObjectId> = roots.iter().copied().collect();
        let mut trees = roots.to_vec();
        while let Some(tree) = trees.pop() {
            for (_, kind, id) in self.read_tree(tree)?.iter() {
                if reached.insert(id) && kind == Kind::Tree {
                    trees.push(id);
                }
            }
        }

        Ok(reached)
    }

    /// Deletes each loose object not in `reached`, each fan-out folder it empties, and each temporary file, but none
    /// written since `before`. Gives how many files it deleted, and how many loose objects remain.
    fn sweep(&self, reached: &HashSet<ObjectId>, before: Option<SystemTime>) -> io::Result<(usize, usize)> {
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((0, 0)),
            Err(error) => return Err(at(Operation::OpenFolder, &self.folder)(error)),
        };
        let (mut deleted, mut loose) = (0, 0);
        for entry in entries {
            let entry = entry.map_err(at(Operation::WalkFolder, &self.folder))?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(TEMPORARY_PREFIX) {
                deleted += usize::from(delete_unused_since(&path, before)?);
                continue;
            }
            if name.len() != 2 || !entry.file_type().map_err(at(Operation::WalkFolder, &self.folder))?.is_dir() {
                continue;
            }
            let mut kept = false;
            for object in fs::read_dir(&path).map_err(at(Operation::OpenFolder, &path))? {
                let object = object.map_err(at(Operation::WalkFolder, &path))?;
                let id = ObjectId::from_hex(&format!("{name}{}", object.file_name().to_string_lossy()));
                if id.is_some_and(|id| reached.contains(&id)) {
                    kept = true;
                    loose += 1;
                } else if delete_unused_since(&object.path(), before)? {
                    deleted += 1;
                } else {
                    kept = true;
                    loose += 1;
                }
            }
            if !kept {
                // A run that writes beside this one may have put an object in the folder since it was listed.
                match fs::remove_dir(&path) {
                    Err(error)
                        if !matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty) =>
                    {
                        return Err(at(Operation::DeleteFolder, &path)(error));
                    }
                    _ => {}
                }
            }
        }

        Ok((deleted, loose))
    }

    /// Writes every object of `reached` into one new pack, then deletes the store's loose objects and its other packs.
    /// The pack is written as each object is read, as Git's `pack-objects` streams its pack, so the store never holds
    /// more than one object in memory. Gives how many files it deleted.
    fn repack(&self, reached: &HashSet<ObjectId>, before: Option<SystemTime>) -> io::Result<usize> {
        let mut ids: Vec<ObjectId> = reached.iter().copied().collect();
        ids.sort_unstable();
        let (pack_path, _) = self.write_pack(&ids, |id| self.read_any(id))?;
        let old: Vec<[PathBuf; 2]> = self.packs()?.iter().map(|pack| pack.paths.clone()).collect();
        *self.packs.write().unwrap_or_else(PoisonError::into_inner) = None;
        // Every reached object is in the new pack now, and no other is wanted but the ones written since `before`.
        let mut deleted = self.sweep(&HashSet::new(), before)?.0;
        for paths in old {
            if paths[0] != pack_path {
                deleted += delete_pack_unused_since(&paths, before)?;
            }
        }

        Ok(deleted)
    }

    /// Writes the objects `ids`, in ID order, whose kind and content `object` gives, into one new pack and its index.
    /// Gives the pack's file and its index's file.
    fn write_pack(
        &self,
        ids: &[ObjectId],
        mut object: impl FnMut(ObjectId) -> io::Result<(Kind, Vec<u8>)>,
    ) -> io::Result<(PathBuf, PathBuf)> {
        let (file, written) = temporary_in(&self.folder, TEMPORARY_PREFIX)?;
        let mut pack = PackWriter::new(file);
        pack.write_all(&pack_header(ids.len())).map_err(at(Operation::WriteFile, &written))?;
        let mut entries = Vec::with_capacity(ids.len());
        for id in ids {
            let (kind, content) = object(*id)?;
            entries.push((*id, pack.length));
            pack.write_all(&entry_header(kind, content.len()))
                .and_then(|()| pack.write_all(&content))
                .map_err(at(Operation::WriteFile, &written))?;
        }
        let trailer = pack.finish().map_err(at(Operation::WriteFile, &written))?;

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
        fs::create_dir_all(&folder).map_err(at(Operation::CreateFolder, &folder))?;
        let name = format!("pack-{}", ObjectId(trailer));
        let (pack_path, index_path) = (folder.join(format!("{name}.pack")), folder.join(format!("{name}.idx")));
        fs::rename(written, &pack_path).map_err(at(Operation::RenameFile, written))?;
        let (mut file, temporary) = temporary_in(&self.folder, TEMPORARY_PREFIX)?;
        file.write_all(&index).map_err(at(Operation::WriteFile, &temporary))?;
        drop(file);
        fs::rename(&temporary, &index_path).map_err(at(Operation::RenameFile, &temporary))?;

        Ok((pack_path, index_path))
    }
}

/// Deletes the file at `path` unless it was [`used_since`] `before`. Gives whether it deleted it: a file that is gone
/// already, as another collection leaves it, is not one.
fn delete_unused_since(path: &Path, before: Option<SystemTime>) -> io::Result<bool> {
    if used_since(path, before)? {
        return Ok(false);
    }

    remove_unless_gone(path)
}

/// Deletes a pack, whose pack file and index file are `paths`, unless either was [`used_since`] `before`, as a pack is
/// one thing: a write marks its pack file alone, and a read its index. The index goes first, so a delete that stops
/// between the two leaves no index that names a pack that is gone. Gives how many files it deleted.
fn delete_pack_unused_since(paths: &[PathBuf; 2], before: Option<SystemTime>) -> io::Result<usize> {
    let [pack, index] = paths;
    if used_since(pack, before)? || used_since(index, before)? {
        return Ok(0);
    }

    Ok(usize::from(remove_unless_gone(index)?) + usize::from(remove_unless_gone(pack)?))
}

/// Whether the file at `path` was written, or found by a write, at `before` or later. A file that is gone was not, and
/// with no `before` none was.
fn used_since(path: &Path, before: Option<SystemTime>) -> io::Result<bool> {
    let Some(before) = before else {
        return Ok(false);
    };
    match fs::metadata(path).and_then(|metadata| Ok(metadata.modified()?.max(metadata.accessed()?))) {
        Ok(used) => Ok(used >= before),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(at(Operation::ReadFile, path)(error)),
    }
}

/// Deletes the file at `path`. Gives whether it was there.
fn remove_unless_gone(path: &Path) -> io::Result<bool> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(at(Operation::DeleteFile, path)(error)),
    }
}

/// Marks the file at `path` as found now, by setting its access time alone to now by the clock of its filesystem, so a
/// collection that started before spares it and no reader sees it written. Gives whether it was there.
fn freshen(path: &Path) -> io::Result<bool> {
    #[cfg(unix)]
    let freshened = {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::CString::new(path.as_os_str().as_bytes())?;
        let times = [
            libc::timespec { tv_sec: 0, tv_nsec: libc::UTIME_NOW },
            libc::timespec { tv_sec: 0, tv_nsec: libc::UTIME_OMIT },
        ];
        // SAFETY: `name` is a NUL-terminated path, and `times` holds the two times `utimensat` reads.
        if unsafe { libc::utimensat(libc::AT_FDCWD, name.as_ptr(), times.as_ptr(), 0) } == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    };
    #[cfg(not(unix))]
    let freshened = fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_times(fs::FileTimes::new().set_accessed(SystemTime::now())));
    match freshened {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(at(Operation::WriteFile, path)(error)),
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
    /// The number by which the batch marks each of the store's packs its writes find an object in, once.
    freshening: u64,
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
        fs::create_dir_all(&self.folder).map_err(at(Operation::CreateFolder, &self.folder))?;
        let (file, path) = temporary_in(&self.folder, TEMPORARY_PREFIX)?;
        let mut file = io::BufWriter::new(file);
        let header = pack_header(0);
        file.write_all(&header).map_err(at(Operation::WriteFile, &path))?;

        Ok(Batch {
            objects: self,
            path,
            pack: Mutex::new(Some(BatchPack { file, length: to_u64(header.len()), entries: BTreeMap::new() })),
            freshening: next_freshening(),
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
        self.write(Kind::Blob, bytes)
    }

    /// Writes `tree` into the batch's pack, unless the store or the batch holds that tree already, and gives its ID.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the store's packs or writing the pack's file.
    pub fn write_tree(&self, tree: &Tree) -> io::Result<ObjectId> {
        self.write(Kind::Tree, &tree.encode())
    }

    /// Writes `content` as an object of `kind` at the end of the batch's pack, unless the store or the batch holds it,
    /// and gives its ID. A write that fails ends the batch's pack, so [`Batch::finish`] fails too.
    fn write(&self, kind: Kind, content: &[u8]) -> io::Result<ObjectId> {
        let id = object_id(&header(kind, content.len()), content);
        if self.objects.holds(id, self.freshening)? {
            return Ok(id);
        }
        let mut guard = self.pack.lock().unwrap_or_else(PoisonError::into_inner);
        let pack = guard.as_mut().ok_or_else(|| at(Operation::WriteFile, &self.path)(failed_batch()))?;
        if pack.entries.contains_key(&id) {
            return Ok(id);
        }
        let entry = entry_header(kind, content.len());
        if let Err(error) = pack.file.write_all(&entry).and_then(|()| pack.file.write_all(content)) {
            *guard = None;
            return Err(at(Operation::WriteFile, &self.path)(error));
        }
        pack.entries.insert(id, pack.length);
        pack.length += to_u64(entry.len() + content.len());

        Ok(id)
    }

    /// Writes the count of the pack's objects into its header and its trailer, the hash of every byte before it, at its
    /// end, as Git fixes a streamed pack's header up, and puts the pack and its index in the store, which every later
    /// read of the store finds. A batch that wrote no object deletes its file and writes nothing.
    ///
    /// # Errors
    ///
    /// Returns the error of an earlier write of the batch, or of writing, reading or renaming the pack's files.
    pub fn finish(self) -> io::Result<()> {
        let pack = self
            .pack
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .ok_or_else(|| at(Operation::WriteFile, &self.path)(failed_batch()))?;
        let written = at(Operation::WriteFile, &self.path);
        let mut file = pack.file.into_inner().map_err(io::IntoInnerError::into_error).map_err(written)?;
        if pack.entries.is_empty() {
            drop(file);
            return fs::remove_file(&self.path).map_err(at(Operation::DeleteFile, &self.path));
        }
        let trailer = (|| {
            file.seek(io::SeekFrom::Start(0))?;
            file.write_all(&pack_header(pack.entries.len()))?;
            file.seek(io::SeekFrom::Start(0))?;
            let mut hasher = blake3::Hasher::new();
            io::copy(&mut file, &mut hasher)?;
            let trailer = *hasher.finalize().as_bytes();
            file.write_all(&trailer)?;

            Ok(trailer)
        })()
        .map_err(at(Operation::WriteFile, &self.path))?;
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
fn header(kind: Kind, length: usize) -> Vec<u8> {
    let mut header = kind.word().to_vec();
    header.push(b' ');
    header.extend_from_slice(length.to_string().as_bytes());
    header.push(0);

    header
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
    let temporary = temporary_ref(path, id)?;

    fs::rename(&temporary, path).map_err(at(Operation::RenameFile, &temporary))
}

/// Makes the ref file at `path` name `id`, by linking a file written beside it to its name, so a reader finds the whole
/// ref or none, and one writer alone makes it, on a folder two machines share too.
///
/// # Errors
///
/// Returns an error of kind [`io::ErrorKind::AlreadyExists`] when the name exists, or the error of writing the ref.
pub fn create_ref(path: &Path, id: ObjectId) -> io::Result<()> {
    let temporary = temporary_ref(path, id)?;
    let linked = fs::hard_link(&temporary, path).map_err(at(Operation::CreateFile, path));
    fs::remove_file(&temporary).map_err(at(Operation::DeleteFile, &temporary))?;

    linked
}

/// A new file beside the ref file at `path`, which names `id`.
fn temporary_ref(path: &Path, id: ObjectId) -> io::Result<PathBuf> {
    let (mut file, temporary) = temporary_in(path.parent().unwrap_or(path), ".tmp")?;
    file.write_all(format!("{id}\n").as_bytes()).map_err(at(Operation::WriteFile, &temporary))?;

    Ok(temporary)
}

/// A new file in `folder` whose name is `prefix` and a random part, created only when no file has it, as `mkstemp`
/// creates one, with the mode any new file gets. Two processes of one process id, as two containers can be, never get
/// one name.
fn temporary_in(folder: &Path, prefix: &str) -> io::Result<(fs::File, PathBuf)> {
    loop {
        let random = getrandom::u64().map_err(|error| at(Operation::CreateFile, folder)(io::Error::other(error)))?;
        let path = folder.join(format!("{prefix}{random:016x}"));
        match fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            file => return Ok((file.map_err(at(Operation::CreateFile, &path))?, path)),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::Duration;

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
    fn two_stores_of_one_folder_with_one_process_id_keep_each_temporary_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("objects");
        fs::create_dir_all(&path).unwrap();
        let other: Vec<PathBuf> =
            (0..2100).map(|count| path.join(format!("{TEMPORARY_PREFIX}{}_{count}", std::process::id()))).collect();
        for temporary in &other {
            fs::write(temporary, b"another build's").unwrap();
        }

        std::thread::scope(|scope| {
            for store in ["first", "second"] {
                let path = &path;
                scope.spawn(move || {
                    let objects = Objects::at(path);
                    let loose: Vec<ObjectId> = (0..1000)
                        .map(|number| objects.write_blob(format!("{store} {number}").as_bytes()).unwrap())
                        .collect();
                    let batch = objects.batch().unwrap();
                    let packed = batch.write_blob(format!("{store} packed").as_bytes()).unwrap();
                    batch.finish().unwrap();

                    assert_eq!(objects.read_blob(packed).unwrap(), format!("{store} packed").as_bytes());
                    for (number, id) in loose.into_iter().enumerate() {
                        assert_eq!(objects.read_blob(id).unwrap(), format!("{store} {number}").as_bytes());
                    }
                });
            }
        });

        for temporary in &other {
            assert_eq!(fs::read(temporary).unwrap(), b"another build's");
        }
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

    /// A collection's moment that every file a test wrote comes before, however coarse the filesystem's clock.
    fn after_every_write() -> SystemTime {
        SystemTime::now() + Duration::from_mins(1)
    }

    fn written(path: &Path, at: SystemTime) {
        let times = fs::FileTimes::new().set_accessed(at).set_modified(at);
        fs::File::options().write(true).open(path).unwrap().set_times(times).unwrap();
    }

    /// A store over Git's `gc.auto`, so a collection deletes and repacks, with every file written a day ago.
    fn old_store_over_gc_auto(objects: &Objects) -> ObjectId {
        let mut tree = Tree::new();
        let mut number = 0;
        let sampled = || fs::read_dir(objects.folder().join(GC_AUTO_SAMPLE)).map_or(0, Iterator::count);
        while number <= GC_AUTO || sampled() <= GC_AUTO.div_ceil(256) {
            tree.insert(number.to_string(), Kind::Blob, objects.write_blob(number.to_string().as_bytes()).unwrap());
            number += 1;
        }
        let root = objects.write_tree(&tree).unwrap();
        let yesterday = SystemTime::now() - Duration::from_hours(24);
        for folder in fs::read_dir(objects.folder()).unwrap() {
            for file in fs::read_dir(folder.unwrap().path()).unwrap() {
                written(&file.unwrap().path(), yesterday);
            }
        }

        root
    }

    #[test]
    fn a_collection_spares_what_is_written_after_its_moment() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let root = old_store_over_gc_auto(&objects);
        let moment = objects.moment().unwrap();
        let beside = objects.write_blob(b"written beside the collection").unwrap();
        written(&objects.path(beside), moment);
        let temporary = objects.folder().join(format!("{TEMPORARY_PREFIX}1_1"));
        fs::write(&temporary, b"being written").unwrap();
        written(&temporary, moment);

        objects.collect(&[root], moment).unwrap();

        assert_eq!(objects.read_blob(beside).unwrap(), b"written beside the collection");
        assert!(temporary.exists());
    }

    #[test]
    fn a_collection_spares_an_old_object_that_a_write_found_after_its_moment() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let root = old_store_over_gc_auto(&objects);
        let unreached = objects.write_blob(b"unreached").unwrap();
        written(&objects.path(unreached), SystemTime::now() - Duration::from_hours(24));
        let moment = objects.moment().unwrap();

        objects.write_blob(b"unreached").unwrap();
        objects.collect(&[root], moment).unwrap();

        assert_eq!(objects.read_blob(unreached).unwrap(), b"unreached");
    }

    #[test]
    fn a_store_reads_an_object_another_process_packed_since_it_listed_the_packs() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let blob = objects.write_blob(b"kept").unwrap();
        let mut tree = Tree::new();
        tree.insert("kept", Kind::Blob, blob);
        let root = objects.write_tree(&tree).unwrap();
        let reader = Objects::at(objects.folder());
        reader.read_blob(blob).unwrap();

        objects.keep_only(&[root]).unwrap();

        assert_eq!(reader.read_blob(blob).unwrap(), b"kept");
    }

    #[test]
    fn a_collection_spares_what_a_live_run_wrote_before_the_collection_started() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let root = old_store_over_gc_auto(&objects);
        let mut run = objects.live().unwrap();
        run.base(&[]).unwrap();
        let unpublished = objects.write_blob(b"not yet named by a ref").unwrap();

        objects.collect(&[root], after_every_write()).unwrap();

        assert_eq!(objects.read_blob(unpublished).unwrap(), b"not yet named by a ref");
    }

    #[test]
    fn a_collection_keeps_the_base_a_live_run_restores_from() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let root = old_store_over_gc_auto(&objects);
        let blob = objects.write_blob(b"of the base").unwrap();
        let mut tree = Tree::new();
        tree.insert("kept", Kind::Blob, blob);
        let base = objects.write_tree(&tree).unwrap();
        let yesterday = SystemTime::now() - Duration::from_hours(24);
        written(&objects.path(blob), yesterday);
        written(&objects.path(base), yesterday);
        let mut run = objects.live().unwrap();
        run.base(&[base]).unwrap();

        objects.collect(&[root], after_every_write()).unwrap();

        assert_eq!(objects.read_blob(blob).unwrap(), b"of the base");
        drop(run);
        assert_eq!(fs::read_dir(objects.live_folder()).unwrap().count(), 0);
    }

    #[test]
    fn a_collection_deletes_nothing_while_a_live_run_has_not_named_its_base() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let root = old_store_over_gc_auto(&objects);
        let _run = objects.live().unwrap();

        assert_eq!(objects.collect(&[root], after_every_write()).unwrap(), 0);
    }

    #[test]
    fn a_collection_deletes_the_file_of_a_run_that_ended_without_deleting_it() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let root = old_store_over_gc_auto(&objects);
        let left = objects.live_folder().join("left");
        fs::create_dir_all(objects.live_folder()).unwrap();
        fs::write(&left, b"").unwrap();

        objects.collect(&[root], after_every_write()).unwrap();

        assert!(!left.exists());
    }

    #[test]
    fn a_store_reads_on_without_a_pack_whose_index_is_damaged() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let kept = objects.write_blob(b"loose").unwrap();
        let batch = objects.batch().unwrap();
        let packed = batch.write_blob(b"packed").unwrap();
        batch.finish().unwrap();
        for file in fs::read_dir(objects.folder().join(PACK_FOLDER)).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_some_and(|extension| extension == "idx") {
                fs::write(&path, b"damaged").unwrap();
            }
        }

        let reopened = Objects::at(objects.folder());

        assert_eq!(reopened.read_blob(kept).unwrap(), b"loose");
        reopened.read_blob(packed).unwrap_err();
    }

    /// A collection that lands between the delete of a pack and of its index, or one that ended there, leaves an index
    /// with no pack.
    #[test]
    fn a_store_reads_on_without_a_pack_whose_file_is_gone() {
        let folder = tempfile::tempdir().unwrap();
        let objects = Objects::at(folder.path().join("objects"));
        let kept = objects.write_blob(b"loose").unwrap();
        let batch = objects.batch().unwrap();
        let packed = batch.write_blob(b"packed").unwrap();
        batch.finish().unwrap();
        for file in fs::read_dir(objects.folder().join(PACK_FOLDER)).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_some_and(|extension| extension == "pack") {
                fs::remove_file(&path).unwrap();
            }
        }

        let reopened = Objects::at(objects.folder());

        assert_eq!(reopened.read_blob(kept).unwrap(), b"loose");
        reopened.read_blob(packed).unwrap_err();
        reopened.write_blob(b"packed").unwrap();
        assert_eq!(reopened.read_blob(packed).unwrap(), b"packed");
    }

    /// A pack file and its index carry their own times, as a write marks the pack and a read the index. The collection's
    /// moment is ahead of the clock, so no read of its own counts as a use.
    #[test]
    fn a_collection_deletes_both_files_of_a_pack_or_neither() {
        for used in [None, Some("pack"), Some("idx")] {
            let folder = tempfile::tempdir().unwrap();
            let objects = Objects::at(folder.path().join("objects"));
            let root = old_store_over_gc_auto(&objects);
            let batch = objects.batch().unwrap();
            batch.write_blob(b"unreached, in a pack").unwrap();
            batch.finish().unwrap();
            let files: Vec<PathBuf> =
                fs::read_dir(objects.folder().join(PACK_FOLDER)).unwrap().map(|file| file.unwrap().path()).collect();
            let moment = SystemTime::now() + Duration::from_hours(1);
            for file in &files {
                let used = file.extension().and_then(|extension| extension.to_str()) == used;
                let at = if used { moment } else { SystemTime::now() - Duration::from_hours(24) };
                written(file, at);
            }

            objects.collect(&[root], moment).unwrap();

            for file in &files {
                assert_eq!(file.exists(), used.is_some(), "{file:?}, with the pack's {used:?} file used");
            }
        }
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

        let deleted = objects.collect(&[root_id], after_every_write()).unwrap();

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

        objects.collect(&[root], after_every_write()).unwrap();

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
        for name in ["one", "two", "three"] {
            tree.insert(name, Kind::Blob, batch.write_blob(name.as_bytes()).unwrap());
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
        batch.finish().unwrap();

        let packs = Objects::at(objects.folder()).packs().unwrap();
        let packed: Vec<Vec<ObjectId>> =
            packs.iter().map(|pack| pack.ids().iter().map(|id| ObjectId(*id)).collect()).collect();
        assert_eq!(packed, [vec![new]]);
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
            for number in 0..size {
                batch.write_blob(format!("{size} {number}").as_bytes()).unwrap();
            }
            batch.finish().unwrap();
        }
        let indexes: Vec<(usize, PathBuf)> = fs::read_dir(objects.folder().join(PACK_FOLDER))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "idx"))
            .map(|path| (Pack::open(&path).unwrap().count, path))
            .collect();

        for newest_is_largest in [false, true] {
            for (size, path) in &indexes {
                let age = if newest_is_largest { *size } else { 5 - *size };
                let file = fs::OpenOptions::new().write(true).open(path).unwrap();
                file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000 * age as u64)).unwrap();
            }

            let listed = Objects::at(objects.folder()).packs().unwrap();

            let sizes: Vec<usize> = listed.iter().map(|pack| pack.count).collect();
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
            let root = batch.write_tree(&tree).unwrap();
            batch.finish().unwrap();

            root
        };
        let pack_files = || fs::read_dir(objects.folder().join(PACK_FOLDER)).unwrap().count();
        let mut roots: Vec<ObjectId> = (0..GC_AUTO_PACK_LIMIT).map(pack).collect();
        objects.collect(&roots, after_every_write()).unwrap();
        assert_eq!(pack_files(), 2 * GC_AUTO_PACK_LIMIT);

        roots.push(pack(GC_AUTO_PACK_LIMIT));
        let last = roots[GC_AUTO_PACK_LIMIT];
        objects.collect(&[last], after_every_write()).unwrap();

        assert_eq!(pack_files(), 2);
        let reopened = Objects::at(objects.folder());
        let (_, id) = reopened.read_tree(last).unwrap().get(b"number").unwrap();
        assert_eq!(reopened.read_blob(id).unwrap(), GC_AUTO_PACK_LIMIT.to_string().as_bytes());
        reopened.read_tree(roots[0]).unwrap_err();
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
