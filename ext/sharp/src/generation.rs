//! The files of a generation of a project's `.sharp` folder, which `mago compile` stores in the folder's `objects` store
//! as Git stores a commit: each file a blob, each folder a tree, and the generation a ref file under `generations/` that
//! names its root tree. The engine, the bridge and mago read a generation's files here, and mago and the engine's tests
//! publish one here, so each is done one way.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use mago_objects::Batch;
use mago_objects::Kind;
use mago_objects::ObjectId;
use mago_objects::Objects;
use mago_objects::Operation;
use mago_objects::Tree;
use mago_objects::at;
use mago_objects::create_ref;
use mago_objects::read_ref;

use crate::native::sharp_native_str;

/// The folder of the `.sharp` folder that holds the store of its generations' files.
pub const OBJECTS: &str = "objects";

/// A generation's store and the trees of its folders, each read once something in it is asked for, so a process that
/// reads a few files reads the trees on their way alone.
struct Files {
    objects: Objects,
    /// The root tree and the tree of each folder read so far, by its path under the generation, with `/` separators, or
    /// none where the generation holds no such folder.
    folders: Mutex<HashMap<Vec<u8>, Option<Arc<Tree>>>>,
}

impl Files {
    /// The files of the generation whose root tree is `root`.
    fn of(objects: Objects, root: ObjectId) -> io::Result<Self> {
        let root = Arc::new(objects.read_tree(root)?);
        let folders = Mutex::new(HashMap::from([(Vec::new(), Some(root))]));

        Ok(Self { objects, folders })
    }

    /// The object of `kind` at `path` under the generation.
    fn entry(&self, path: &[u8], kind: Kind) -> io::Result<Option<ObjectId>> {
        let (folder, name) = match path.iter().rposition(|byte| *byte == b'/') {
            Some(slash) => (&path[..slash], &path[slash + 1..]),
            None => (&path[..0], path),
        };
        let held = self
            .folders
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(folder)
            .cloned();
        let tree = match held {
            Some(tree) => tree,
            None => {
                let id = self.entry(folder, Kind::Tree)?;
                let tree = id
                    .map(|id| self.objects.read_tree(id))
                    .transpose()?
                    .map(Arc::new);
                self.folders
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(folder.to_vec(), tree.clone());
                tree
            }
        };

        Ok(tree
            .and_then(|tree| tree.get(name))
            .and_then(|(found, id)| (found == kind).then_some(id)))
    }
}

/// The folder of the `.sharp` folder that holds the ref of each generation under its number.
const GENERATIONS: &str = "generations";

/// The root tree and the files of the generation the process read last in each `.sharp` folder, by the folder, and the
/// ref [`sharp_keep_generation`] had it read for good.
type Read = HashMap<PathBuf, (ObjectId, Arc<Files>, Option<PathBuf>)>;

/// The generations the process read. A reader reads the ref each time, since a ref names whichever tree its compile
/// published, and walks the tree only when the ref names another one, so a process keeps one generation's files per
/// folder.
static READ: Mutex<Option<Read>> = Mutex::new(None);

/// The files of the generation whose ref is at `generation`, in the `generations` folder of a `.sharp` folder, or none
/// while no ref names a tree there.
fn files(generation: &Path) -> io::Result<Option<Arc<Files>>> {
    let Some(compiled) = generation.parent().and_then(Path::parent) else {
        return Ok(None);
    };
    if let Some((_, files, Some(kept))) = READ
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_default()
        .get(compiled)
        && kept == generation
    {
        return Ok(Some(Arc::clone(files)));
    }
    let Some(root) = read_ref(generation) else {
        return Ok(None);
    };
    if let Some((read, files, _)) = READ
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_default()
        .get(compiled)
        && *read == root
    {
        return Ok(Some(Arc::clone(files)));
    }
    let objects = Objects::at(compiled.join(OBJECTS));
    let files = Arc::new(Files::of(objects, root)?);
    READ.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_default()
        .insert(compiled.to_path_buf(), (root, Arc::clone(&files), None));

    Ok(Some(files))
}

/// Reads the generation whose ref is at `generation` once for the whole process, which ends before anything replaces
/// what the ref names, as each process of a test run does and every process that reads an install's own library.
///
/// # Safety
///
/// `generation` points to that many readable bytes.
#[cfg(unix)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_keep_generation(generation: sharp_native_str) {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let generation = Path::new(OsStr::from_bytes(unsafe { generation.bytes() }));
    if !matches!(files(generation), Ok(Some(_))) {
        return;
    }
    let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);
    let folder = generation.parent().and_then(Path::parent);
    if let Some((_, _, kept)) = folder.and_then(|folder| read.as_mut()?.get_mut(folder)) {
        *kept = Some(generation.to_path_buf());
    }
}

/// The bytes of the file at `relative`, a path under the generation whose ref is at `generation`, or none when no ref
/// names a tree there or its tree holds no such file.
///
/// # Errors
///
/// Returns the error of reading the generation's store.
pub fn generation_file(generation: &Path, relative: &Path) -> io::Result<Option<Vec<u8>>> {
    let Some(files) = files(generation)? else {
        return Ok(None);
    };
    match files.entry(relative.as_os_str().as_encoded_bytes(), Kind::Blob)? {
        Some(id) => files.objects.read_blob(id).map(Some),
        None => Ok(None),
    }
}

/// Whether the generation whose ref is at `generation` holds a file at `relative`, with no read of its bytes.
///
/// # Errors
///
/// Returns the error of reading the generation's store.
pub fn generation_has_file(generation: &Path, relative: &Path) -> io::Result<bool> {
    generation_has_files(generation, [relative])
}

/// Whether the generation whose ref is at `generation` holds each file of `relatives`, paths under it, reading the
/// generation's ref once for all of them.
///
/// # Errors
///
/// Returns the error of reading the generation's store.
pub fn generation_has_files<'a>(
    generation: &Path,
    relatives: impl IntoIterator<Item = &'a Path>,
) -> io::Result<bool> {
    let Some(files) = files(generation)? else {
        return Ok(false);
    };
    for relative in relatives {
        if files
            .entry(relative.as_os_str().as_encoded_bytes(), Kind::Blob)?
            .is_none()
        {
            return Ok(false);
        }
    }

    Ok(true)
}

/// Gives `bytes` the bytes of the file at `relative` under the generation whose ref is at `generation`, as
/// [`generation_file`] reads them, and returns true, or returns false when there is no such file or the store can't
/// be read. The caller frees the bytes with `sharp_native_str_free`.
///
/// # Safety
///
/// `generation` and `relative` point to that many readable bytes, and `bytes` to a writable `sharp_native_str`.
#[cfg(unix)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_generation_file(
    generation: sharp_native_str,
    relative: sharp_native_str,
    bytes: *mut sharp_native_str,
) -> bool {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let generation = Path::new(OsStr::from_bytes(unsafe { generation.bytes() }));
    let relative = Path::new(OsStr::from_bytes(unsafe { relative.bytes() }));
    match generation_file(generation, relative) {
        Ok(Some(read)) => {
            unsafe { bytes.write(read.into()) };
            true
        }
        _ => false,
    }
}

/// The ref of the newest generation of the `.sharp` folder `compiled_folder`: the entry of its `generations` folder with
/// the highest number, or the first while it holds none.
fn newest_generation(compiled_folder: &Path) -> PathBuf {
    let generations = compiled_folder.join(GENERATIONS);
    let newest = std::fs::read_dir(&generations)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<u64>().ok())
        .max()
        .unwrap_or(1);

    generations.join(newest.to_string())
}

/// The number of the generation whose ref is `newest`, which [`newest_generation`] gave, or 0 when there is none.
pub fn generation_number(newest: &Path) -> u64 {
    if newest.symlink_metadata().is_err() {
        return 0;
    }

    newest
        .file_name()
        .and_then(|name| name.to_str()?.parse().ok())
        .unwrap_or(0)
}

/// The changes to a folder of a generation being published: the new blob of each file, or none where the file goes,
/// and the changes to each folder in it, by the bytes of its name.
#[derive(Default)]
struct Changes {
    files: BTreeMap<Vec<u8>, Option<ObjectId>>,
    folders: BTreeMap<Vec<u8>, Changes>,
}

/// Writes through `batch` the tree `previous`, or an empty one, with `changes` made to it, and gives its ID, or none
/// when it names nothing. It reads from `objects` only the trees of the folders a change reaches, and every other
/// folder keeps its tree's ID, as Git's cache tree keeps the tree of each folder none of whose files changed.
fn edit_tree(
    objects: &Objects,
    batch: &Batch<'_>,
    previous: Option<ObjectId>,
    changes: Changes,
) -> io::Result<Option<ObjectId>> {
    let mut tree = match previous {
        Some(id) => objects.read_tree(id)?,
        None => Tree::new(),
    };
    for (name, blob) in changes.files {
        match blob {
            Some(id) => tree.insert(name, Kind::Blob, id),
            None => tree.remove(&name),
        }
    }
    for (name, inner) in changes.folders {
        let held = tree
            .get(&name)
            .and_then(|(kind, id)| (kind == Kind::Tree).then_some(id));
        match edit_tree(objects, batch, held, inner)? {
            Some(id) => tree.insert(name, Kind::Tree, id),
            None => tree.remove(&name),
        }
    }
    if tree.is_empty() {
        return Ok(None);
    }

    batch.write_tree(&tree).map(Some)
}

/// Publishes a generation of the `.sharp` folder `compiled_folder`, whose store is `objects`, made from the root tree
/// `previous`, or from no file, with `changes` made to it: the bytes of each path under the generation, with `/`
/// separators, with the blob `batch` wrote or the store holds, or with none where the file goes. Writes the tree of each folder a change reaches through
/// `batch`, puts the batch's pack in the store, then creates the root tree's ref in the `generations` folder, numbered
/// one past `from`, the [`generation_number`] its caller started from, which replaces no name, so a process that is
/// running keeps reading the generation it started on. Gives the new ref's path, or none when another publish overtook
/// the caller: the newest generation is no longer `from`, or the new name exists, as on a folder two machines share,
/// whose lock holds off neither.
///
/// # Errors
///
/// Returns the error of reading a tree, of writing a tree, the pack or the ref, or of creating the `generations`
/// folder, each naming its operation and its path.
pub fn publish_generation(
    objects: &Objects,
    batch: Batch<'_>,
    compiled_folder: &Path,
    from: u64,
    previous: Option<ObjectId>,
    changes: impl IntoIterator<Item = (Vec<u8>, Option<ObjectId>)>,
) -> io::Result<Option<PathBuf>> {
    let mut root = Changes::default();
    for (path, blob) in changes {
        let mut folder = &mut root;
        let mut parts: Vec<&[u8]> = path.split(|&byte| byte == b'/').collect();
        let name = parts.pop().unwrap_or_default().to_vec();
        for part in parts {
            folder = folder.folders.entry(part.to_vec()).or_default();
        }
        folder.files.insert(name, blob);
    }
    let tree = match edit_tree(objects, &batch, previous, root)? {
        Some(tree) => tree,
        None => batch.write_tree(&Tree::new())?,
    };
    batch.finish()?;
    if generation_number(&newest_generation(compiled_folder)) != from {
        return Ok(None);
    }
    let generations = compiled_folder.join(GENERATIONS);
    std::fs::create_dir_all(&generations).map_err(at(Operation::CreateFolder, &generations))?;
    let published = generations.join((from + 1).to_string());
    match create_ref(&published, tree) {
        Ok(()) => Ok(Some(published)),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(None),
        Err(error) => Err(error),
    }
}

/// Publishes a generation of the `.sharp` folder `compiled_folder` from its newest one, with the file at `relative`
/// holding `bytes`, or with no file there when `bytes` is none, and starts again from the newest one when another
/// publish overtook it.
fn replace_generation_file(
    compiled_folder: &Path,
    relative: &Path,
    bytes: Option<&[u8]>,
) -> io::Result<()> {
    loop {
        let newest = newest_generation(compiled_folder);
        let from = generation_number(&newest);
        let previous = read_ref(&newest);
        let objects = Objects::at(compiled_folder.join(OBJECTS));
        let batch = objects.batch()?;
        let blob = match bytes {
            Some(bytes) => Some(batch.write_blob(bytes)?),
            None => None,
        };
        let published = publish_generation(
            &objects,
            batch,
            compiled_folder,
            from,
            previous,
            [(relative.as_os_str().as_encoded_bytes().to_vec(), blob)],
        )?;
        if published.is_some() {
            return Ok(());
        }
    }
}

/// The `.sharp` folder of the project at `root`, of that many bytes, and `relative`'s path.
///
/// # Safety
///
/// `root` and `relative` point to that many readable bytes.
#[cfg(unix)]
unsafe fn project_paths(root: sharp_native_str, relative: sharp_native_str) -> (PathBuf, PathBuf) {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    (
        Path::new(OsStr::from_bytes(unsafe { root.bytes() })).join(".sharp"),
        Path::new(OsStr::from_bytes(unsafe { relative.bytes() })).to_path_buf(),
    )
}

/// Gives `bytes` the bytes of the file at `relative` under the newest generation of the project at `root`, as
/// [`generation_file`] reads them, and returns true, or returns false when there is no such file. The engine's tests
/// read a generation through it. The caller frees the bytes with `sharp_native_str_free`.
///
/// # Safety
///
/// `root` and `relative` point to that many readable bytes, and `bytes` to a writable `sharp_native_str`.
#[cfg(unix)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_generation_read(
    root: sharp_native_str,
    relative: sharp_native_str,
    bytes: *mut sharp_native_str,
) -> bool {
    let (compiled_folder, relative) = unsafe { project_paths(root, relative) };
    match generation_file(&newest_generation(&compiled_folder), &relative) {
        Ok(Some(read)) => {
            unsafe { bytes.write(read.into()) };
            true
        }
        _ => false,
    }
}

/// Publishes a generation of the project at `root` from its newest one, with the file at `relative` holding `bytes`, or
/// with no file there when `remove`, as [`publish_generation`] publishes one, and returns whether it did. The engine's
/// tests rewrite a generation through it.
///
/// # Safety
///
/// `root`, `relative` and `bytes` point to that many readable bytes.
#[cfg(unix)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_generation_write(
    root: sharp_native_str,
    relative: sharp_native_str,
    bytes: sharp_native_str,
    remove: bool,
) -> bool {
    let (compiled_folder, relative) = unsafe { project_paths(root, relative) };
    let bytes = if remove {
        None
    } else {
        Some(unsafe { bytes.bytes() })
    };

    replace_generation_file(&compiled_folder, &relative, bytes).is_ok()
}
