//! The index of the repeated-code check, which stays between saves: each source file's method codes, and the places of
//! each hash. A save hashes and looks up only the methods of the files a scan read again, and reads the codes of a file
//! only when it changed them or holds code another method holds.

use std::sync::Arc;

use mago_codex::method_code::MethodEntry;
use mago_codex::signature::FileSignature;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_objects::Batch;
use mago_objects::Kind;
use mago_objects::ObjectId;
use mago_objects::Objects;
use mago_objects::Tree;

use crate::error::OrchestratorError;

/// A method, by its file and where it stands among the file's [`MethodEntry`]s.
type Place = (FileId, u32);

/// The places of each hash of a whole method, or of a block.
type Hashes = HashMap<u64, Vec<Place>>;

/// A file whose codes an update changed: the ID of its old codes' blob, and its new codes.
type Changed = (FileId, Option<ObjectId>, Option<Arc<[MethodEntry]>>);

/// What the index holds of one file, which stands while the file's content and signature do.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Indexed {
    content: [u8; 16],
    signature: u64,
    /// The ID of the blob of the file's codes.
    codes: [u8; 32],
}

/// What every save reads of the index.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct Header {
    files: HashMap<FileId, Indexed>,
    /// Each hash of a whole method that two methods hold, with its places.
    repeated_methods: Hashes,
    /// Each hash of a block that two methods hold, with its places.
    repeated_blocks: Hashes,
}

/// Every place of every hash, which only a save that changed a method's code reads.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct Places {
    methods: Hashes,
    blocks: Hashes,
}

#[derive(Debug, Default)]
pub(super) struct RepeatedIndex {
    header: Header,
    /// The blob of the header, while it stands as stored.
    header_id: Option<ObjectId>,
    /// The places, once read or built.
    places: Option<Places>,
    /// The blob of the places, while they stand as stored.
    places_id: Option<ObjectId>,
    /// The codes read or built, by the ID of their blob.
    codes: HashMap<ObjectId, Arc<[MethodEntry]>>,
    /// How many updates changed a file, and for each bucket of files the count its files last changed at, so a store
    /// writes again only the trees of the buckets changed since it last wrote them.
    version: u64,
    changed_at: HashMap<u8, u64>,
}

/// The index's objects in a store: its header, its places and the tree of its codes.
#[derive(Debug, Clone)]
pub(super) struct StoredIndex {
    pub(super) header: ObjectId,
    pub(super) places: ObjectId,
    /// The tree of the codes, and what it names: a tree for each bucket of files, which names those files' codes.
    pub(super) codes: (ObjectId, Tree),
    /// The index's version when this store last wrote it.
    version: u64,
}

/// The bucket of `file`, one of 256, so a save writes a tree of few files again, not one of every file.
#[allow(clippy::cast_possible_truncation)]
fn bucket(file: FileId) -> u8 {
    file.as_u64() as u8
}

impl RepeatedIndex {
    /// The index whose `header`, `places` and tree of codes `codes` `objects` hold, when they read, with those objects.
    pub(super) fn restore(
        objects: &Objects,
        header: ObjectId,
        places: ObjectId,
        codes: ObjectId,
    ) -> Option<(Self, StoredIndex)> {
        let index = Self {
            header: super::decoded(objects, header)?,
            header_id: Some(header),
            places_id: Some(places),
            ..Self::default()
        };
        let stored = StoredIndex { header, places, codes: (codes, objects.read_tree(codes).ok()?), version: 0 };

        Some((index, stored))
    }

    /// Takes the codes of each of `files`, the project's source files with their content hashes and signatures, whose
    /// content or signature changed, and drops each file no longer among them.
    ///
    /// # Panics
    ///
    /// Panics when `source` no longer holds a readable blob the index names, or codes don't encode.
    pub(super) fn update<'files>(
        &mut self,
        files: impl Iterator<Item = (FileId, [u8; 16], &'files FileSignature)>,
        source: Option<&Objects>,
    ) {
        self.version += 1;
        let mut gone: HashSet<FileId> = self.header.files.keys().copied().collect();
        let mut changed: Vec<Changed> = Vec::new();
        for (file, content, signature) in files {
            gone.remove(&file);
            let old = self.header.files.get(&file).copied();
            if old.is_some_and(|old| old.content == content && old.signature == signature.hash) || !signature.coded {
                continue;
            }
            let entries: Arc<[MethodEntry]> = signature.method_codes().into();
            let bytes = super::encode(&entries.as_ref()).unwrap_or_else(|error| panic!("{error}"));
            let id = ObjectId::of_blob(&bytes);
            let old_id = old.map(|old| ObjectId::from_bytes(old.codes));
            self.header.files.insert(file, Indexed { content, signature: signature.hash, codes: *id.as_bytes() });
            self.header_id = None;
            if old_id == Some(id) {
                continue;
            }
            self.codes.insert(id, Arc::clone(&entries));
            self.changed_at.insert(bucket(file), self.version);
            // A new file with no such method changes no place.
            if old_id.is_some() || !entries.is_empty() {
                changed.push((file, old_id, Some(entries)));
            }
        }
        for file in gone {
            if let Some(old) = self.header.files.remove(&file) {
                self.header_id = None;
                self.changed_at.insert(bucket(file), self.version);
                changed.push((file, Some(ObjectId::from_bytes(old.codes)), None));
            }
        }
        if changed.is_empty() {
            return;
        }

        let old_codes: Vec<Option<Arc<[MethodEntry]>>> =
            changed.iter().map(|(_, old, _)| old.map(|old| self.read(old, source))).collect();
        let places_id = self.places_id.take();
        let places = self.places.get_or_insert_with(|| places_id.map_or_else(Places::default, |id| read(source, id)));
        let mut methods = HashSet::default();
        let mut blocks = HashSet::default();
        for ((file, _, new), old) in changed.iter().zip(&old_codes) {
            for entry in old.iter().flat_map(|old| old.iter()) {
                remove(&mut places.methods, entry.code.hash, *file);
                methods.insert(entry.code.hash);
                for &(hash, _) in &entry.code.blocks {
                    remove(&mut places.blocks, hash, *file);
                    blocks.insert(hash);
                }
            }
            for (index, entry) in new.iter().flat_map(|new| new.iter()).enumerate() {
                let place = (*file, index as u32);
                places.methods.entry(entry.code.hash).or_default().push(place);
                methods.insert(entry.code.hash);
                for &(hash, _) in &entry.code.blocks {
                    places.blocks.entry(hash).or_default().push(place);
                    blocks.insert(hash);
                }
            }
        }
        for hash in methods {
            keep_repeated(&mut self.header.repeated_methods, hash, places.methods.get(&hash));
        }
        for hash in blocks {
            keep_repeated(&mut self.header.repeated_blocks, hash, places.blocks.get(&hash));
        }
    }

    /// Each method whose code or block another method holds, as the codes of its file and its place among them, in the
    /// order of `name` of the files and then as each file writes them.
    ///
    /// # Panics
    ///
    /// Panics when `source` no longer holds a readable blob the index names.
    pub(super) fn repeated<Name>(
        &mut self,
        source: Option<&Objects>,
        name: impl Fn(FileId) -> Name,
    ) -> Vec<(FileId, Arc<[MethodEntry]>, u32)>
    where
        Name: Ord,
    {
        let hashes = self.header.repeated_methods.values().chain(self.header.repeated_blocks.values());
        let mut places: Vec<Place> = hashes.flatten().copied().collect();
        places.sort_by_cached_key(|&(file, index)| (name(file), index));
        places.dedup();

        places
            .into_iter()
            .map(|(file, index)| {
                let id = ObjectId::from_bytes(self.header.files[&file].codes);

                (file, self.read(id, source), index)
            })
            .collect()
    }

    fn read(&mut self, id: ObjectId, source: Option<&Objects>) -> Arc<[MethodEntry]> {
        Arc::clone(self.codes.entry(id).or_insert_with(|| read::<Vec<MethodEntry>>(source, id).into()))
    }

    /// Writes into `batch` each of the index's objects that `stored`, the index of the store the batch writes into,
    /// doesn't name. What the service never read is copied from `source`, the store it last stored the index in or
    /// restored it from.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when an object does not encode, can't be copied or a write fails.
    pub(super) fn store(
        &self,
        batch: &Batch<'_>,
        stored: Option<&StoredIndex>,
        source: Option<&Objects>,
    ) -> Result<StoredIndex, OrchestratorError> {
        let copy = |id: ObjectId| -> Result<(), OrchestratorError> {
            let Some(source) = source else {
                return Err(OrchestratorError::General(format!(
                    "The state of the analysis can't be stored: no store holds the object {id} of its method codes."
                )));
            };
            batch.write_blob(&source.read_blob(id).map_err(super::not_stored)?).map_err(super::not_stored)?;

            Ok(())
        };
        let write = |value: Vec<u8>| batch.write_blob(&value).map_err(super::not_stored);
        let header = match self.header_id {
            Some(id) if stored.is_some_and(|stored| stored.header == id) => id,
            _ => write(super::encode(&self.header)?)?,
        };
        let places = match (self.places_id, &self.places) {
            (Some(id), _) if stored.is_some_and(|stored| stored.places == id) => id,
            (_, Some(places)) => write(super::encode(places)?)?,
            (Some(id), None) => {
                copy(id)?;
                id
            }
            (None, None) => write(super::encode(&Places::default())?)?,
        };
        let changed = |bucket: u8| {
            stored.is_none_or(|stored| self.changed_at.get(&bucket).is_some_and(|at| *at > stored.version))
        };
        let mut trees: HashMap<u8, Tree> = HashMap::default();
        for (file, indexed) in self.header.files.iter().filter(|(file, _)| changed(bucket(**file))) {
            let id = ObjectId::from_bytes(indexed.codes);
            match self.codes.get(&id) {
                Some(entries) => {
                    write(super::encode(&entries.as_ref())?)?;
                }
                None if stored.is_none() => copy(id)?,
                None => {}
            }
            trees.entry(bucket(*file)).or_default().insert(id.to_string(), Kind::Blob, id);
        }
        let codes = match stored {
            Some(stored) if !self.changed_at.values().any(|at| *at > stored.version) => stored.codes.clone(),
            _ => {
                let mut tree = stored.map_or_else(Tree::new, |stored| stored.codes.1.clone());
                for bucket in (0..=u8::MAX).filter(|bucket| changed(*bucket)) {
                    let name = format!("{bucket:02x}");
                    match trees.get(&bucket) {
                        Some(files) => {
                            let id = batch.write_tree(files).map_err(super::not_stored)?;
                            tree.insert(name, Kind::Tree, id);
                        }
                        None => tree.remove(name.as_bytes()),
                    }
                }

                (batch.write_tree(&tree).map_err(super::not_stored)?, tree)
            }
        };

        Ok(StoredIndex { header, places, codes, version: self.version })
    }
}

/// What the blob `id` of `source` holds.
///
/// # Panics
///
/// Panics when no store holds it, which every analysis it gave names.
fn read<T>(source: Option<&Objects>, id: ObjectId) -> T
where
    T: serde::de::DeserializeOwned,
{
    source
        .and_then(|source| super::decoded(source, id))
        .unwrap_or_else(|| panic!("The object {id} of the stored analysis's method codes can't be read."))
}

/// Takes the places of `file` out of `hash`'s.
fn remove(hashes: &mut Hashes, hash: u64, file: FileId) {
    if let Some(places) = hashes.get_mut(&hash) {
        places.retain(|(other, _)| *other != file);
        if places.is_empty() {
            hashes.remove(&hash);
        }
    }
}

/// Keeps `places` of `hash` in `repeated` while two methods hold it.
fn keep_repeated(repeated: &mut Hashes, hash: u64, places: Option<&Vec<Place>>) {
    match places.filter(|places| places.iter().any(|place| *place != places[0])) {
        Some(places) => {
            repeated.insert(hash, places.clone());
        }
        None => {
            repeated.remove(&hash);
        }
    }
}
