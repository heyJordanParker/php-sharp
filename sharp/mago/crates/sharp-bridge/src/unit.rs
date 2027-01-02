//! The `.sharpc` compiled file the engine runs.
//!
//! A file is a header, then the paths of the inputs it read, the tree, the texts, the code, and the texts of those paths,
//! each section starting where the one before it ends. [`encode`] writes the tree and the texts, and no code, for the
//! engine to compile, and [`with_code`] adds the code it gave, which is the file the engine runs. The tree stays beside
//! the code, as a ReadyToRun assembly keeps its IL beside its native code: a run loads the code, and a preload, which
//! persists only a script it compiled, compiles the tree. It names
//! its inputs and holds no stamp of them: a generation's [`GENERATION_INPUTS`] file stamps each input once. `ext/sharp`
//! reads a file by casting its bytes, so every field and section is aligned for its type, padding is zero, and the file
//! is little-endian.

#![allow(clippy::big_endian_bytes, clippy::little_endian_bytes)]

use std::borrow::Borrow;
use std::ffi::OsString;
use std::fs::Metadata;
use std::io;
use std::mem::offset_of;
use std::mem::size_of;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;

use mago_codex::signature::FileSignature;
use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_database::file::File;
use mago_database::file::nanos_since_epoch;
use mago_database::loader::EntryKind;
use mago_database::loader::ListedFolder;
use mago_database::loader::ListedFolders;
use mago_database::loader::Status;
use mago_database::markup::is_sharp_name;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_hash::HashSetExt;
use mago_word::Word;
use xxhash_rust::xxh3::Xxh3;
use xxhash_rust::xxh3::xxh3_128;

use crate::SHARP_UNIT_ABI;
use crate::Unit;
use crate::sharp_node;
use crate::sharp_str;
use crate::store_text;

#[cfg(target_endian = "big")]
compile_error!("a .sharpc file is little-endian, and the engine reads it by casting its bytes");

pub const SHARP_UNIT_MAGIC: [u8; 8] = *b"SHARPC\0\0";

/// The folder at the workspace root, and at each package root, that holds every compiled file.
pub const COMPILED_FOLDER: &str = ".sharp";

/// The folder in [`COMPILED_FOLDER`] that holds each generation under its number.
///
/// Each entry is named by its number in decimal: a ref file that names the generation's root tree in the folder's
/// `objects` store, as a file of `.git/refs` names a commit.
///
/// Each compile writes the blob of each file that changed and a new tree for each folder on their paths, and publishes
/// the new root tree under the next number, so no name is ever replaced and a running process keeps the generation it
/// started on. Every reader reads the generation [`newest_generation`] gives, through `sharp::generation_file`.
pub const GENERATIONS: &str = "generations";

/// The newest generation of the `.sharp` folder `compiled_folder`: its [`GENERATIONS`] entry with the highest number,
/// or the entry numbered 1, which holds no file, while it has none.
#[must_use]
pub fn newest_generation(compiled_folder: &Path) -> PathBuf {
    let generations = compiled_folder.join(GENERATIONS);
    let newest = std::fs::read_dir(&generations)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<u64>().ok())
        .max()
        .unwrap_or(1);

    generations.join(newest.to_string())
}

/// The file in a generation's root tree that lists every input the generation's compiled files record, once each.
///
/// [`generation_inputs`] writes it, so a process checks the generation's inputs at its first load without opening a
/// compiled file.
pub const GENERATION_INPUTS: &str = "generation.inputs";

/// The last segment of an input that stands for the `.sharp` files of its folder, as in `app/Shop/*.sharp`.
///
/// Its stamp is the listing of the names of the regular files whose name ends in `.sharp` after at least one other
/// byte, and of the folders whose name starts with an ASCII uppercase letter, as a namespace part does, each with a `/`
/// after it, each followed by a newline, in byte order: its size is the listing's length, its modification time zero,
/// and its hash the listing's. A link counts as what it reaches, and a link that reaches nothing is left out. A file or
/// a namespace folder appearing or going changes it, and an edit doesn't.
pub const SOURCE_LISTING: &str = "*.sharp";

/// The first bytes of a `.sharpc` file. Every 16-byte hash is xxh3-128 in canonical big-endian order.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct sharp_unit_header {
    /// `SHARP_UNIT_MAGIC`.
    pub magic: [u8; 8],
    /// `SHARP_UNIT_ABI` of the checker that wrote the file.
    pub abi: [u8; 16],
    /// Names the compiled code.
    pub key: [u8; 16],
    pub source_hash: [u8; 16],
    pub source_size: u64,
    pub node_count: u32,
    pub children_count: u32,
    /// A `SHARP_AST_STMT_LIST`.
    pub root: u32,
    pub texts_size: u32,
    /// The size of the code the engine compiled the tree to, which follows the texts. Zero in the file [`encode`]
    /// writes, which holds the tree for the engine to compile, and in a file the standard library ships, whose code the
    /// engine reads from beside itself. A file whose code the engine compiled holds the tree as well.
    pub code_size: u32,
    /// How many [`sharp_input_path`] entries follow the header.
    pub input_count: u32,
    /// The size of the texts of those entries' paths, the file's last section.
    pub input_texts_size: u32,
    /// The hash of every byte after the header. The engine refuses a file whose sections changed after it was
    /// written, as a damaged or partly written one.
    pub sections_hash: [u8; 16],
    /// The hash of the file's declarations, as [`declarations_hash`] gives it, which each file that reads this one
    /// records and the engine compares instead of the source's stamp.
    pub declarations_hash: [u8; 16],
}

/// The first bytes of a generation's [`GENERATION_INPUTS`] file, which names what every compiled file of the
/// generation was compiled by and against, so a compiled file holds its code alone.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct sharp_generation_header {
    /// `SHARP_UNIT_MAGIC`.
    pub magic: [u8; 8],
    /// `SHARP_UNIT_ABI` of the checker that wrote the generation.
    pub abi: [u8; 16],
    /// The build ID of the checker that wrote the generation.
    pub checker: [u8; 16],
    /// The native fingerprint of the standard library the generation's files were compiled against, which the engine
    /// compares with its own `SHARP_NATIVE`. All zero when the project holds no standard library.
    pub native_fingerprint: [u8; 16],
    /// The version Composer installed that standard library at, which the engine's refusal names. Empty when Composer
    /// reports none.
    pub library_version: sharp_str,
    pub input_count: u32,
    pub texts_size: u32,
    /// How many of the inputs, listed first, every compiled file of the generation reads beside its own: the sources
    /// every file reads and `composer.lock`. The engine checks them for a file of a generation it didn't find current.
    pub every_file_count: u32,
}

/// A file a compiled file read, which its generation's [`GENERATION_INPUTS`] file stamps.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct sharp_input_path {
    /// Workspace-relative, with `/` separators, in the file's `input_texts_size` bytes of texts.
    pub path: sharp_str,
    /// Whether the file read it through its declarations, so its stamp is the input of the generation that names a
    /// `declarations_hash`, or by its stamp, which is the input that names none. Zero or one.
    pub by_declarations: u32,
    /// Zero.
    pub reserved: u32,
}

/// The stamp of a file the compiled files of a generation read, as the generation's inputs list holds it.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct sharp_input {
    /// Workspace-relative, with `/` separators.
    pub path: sharp_str,
    pub size: u64,
    pub mtime_ns: i64,
    pub hash: [u8; 16],
    /// For a `.sharp` file of the project whose declarations or bodies the compiled file reads, the
    /// `declarations_hash` of that file's compiled file, so an edit that changes none of its declarations leaves the
    /// input current. All zero for every other input, which holds while its stamp does.
    pub declarations_hash: [u8; 16],
}

const _: () = {
    assert!(size_of::<sharp_unit_header>() == 128, "the header is 128 bytes");
    assert!(offset_of!(sharp_unit_header, abi) == 8, "abi is at 8");
    assert!(offset_of!(sharp_unit_header, key) == 24, "key is at 24");
    assert!(offset_of!(sharp_unit_header, source_hash) == 40, "source_hash is at 40");
    assert!(offset_of!(sharp_unit_header, source_size) == 56, "source_size is at 56");
    assert!(offset_of!(sharp_unit_header, node_count) == 64, "node_count is at 64");
    assert!(offset_of!(sharp_unit_header, children_count) == 68, "children_count is at 68");
    assert!(offset_of!(sharp_unit_header, root) == 72, "root is at 72");
    assert!(offset_of!(sharp_unit_header, texts_size) == 76, "texts_size is at 76");
    assert!(offset_of!(sharp_unit_header, code_size) == 80, "code_size is at 80");
    assert!(offset_of!(sharp_unit_header, input_count) == 84, "input_count is at 84");
    assert!(offset_of!(sharp_unit_header, input_texts_size) == 88, "input_texts_size is at 88");
    assert!(offset_of!(sharp_unit_header, sections_hash) == 92, "sections_hash is at 92");
    assert!(offset_of!(sharp_unit_header, declarations_hash) == 108, "declarations_hash is at 108");
    assert!(size_of::<sharp_input_path>() == 16, "an input path is 16 bytes");
    assert!(offset_of!(sharp_input_path, by_declarations) == 8, "an input path's by_declarations is at 8");
    assert!(size_of::<sharp_generation_header>() == 76, "the generation's header is 76 bytes");
    assert!(offset_of!(sharp_generation_header, abi) == 8, "a generation's abi is at 8");
    assert!(offset_of!(sharp_generation_header, checker) == 24, "a generation's checker is at 24");
    assert!(offset_of!(sharp_generation_header, native_fingerprint) == 40, "its native_fingerprint is at 40");
    assert!(offset_of!(sharp_generation_header, library_version) == 56, "its library_version is at 56");
    assert!(offset_of!(sharp_generation_header, input_count) == 64, "its input_count is at 64");
    assert!(offset_of!(sharp_generation_header, texts_size) == 68, "its texts_size is at 68");
    assert!(offset_of!(sharp_generation_header, every_file_count) == 72, "its every_file_count is at 72");
    assert!(size_of::<sharp_input>() == 56, "an input is 56 bytes");
    assert!(offset_of!(sharp_input, size) == 8, "an input's size is at 8");
    assert!(offset_of!(sharp_input, mtime_ns) == 16, "an input's mtime_ns is at 16");
    assert!(offset_of!(sharp_input, hash) == 24, "an input's hash is at 24");
    assert!(offset_of!(sharp_input, declarations_hash) == 40, "an input's declarations_hash is at 40");
    assert!(size_of::<sharp_node>() == 56, "a node is 56 bytes");
};

/// An input before the encoder stores its path in the texts.
///
/// An input no file was at when it was stamped is absent: its size, modification time and hash are all zero. A file
/// that exists never has that stamp, because the hash of an empty file is not zero.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Input {
    /// Workspace-relative, with `/` separators.
    pub path: Vec<u8>,
    pub size: u64,
    pub mtime_ns: i64,
    pub hash: [u8; 16],
    /// As `sharp_input` holds it: the `declarations_hash` of the compiled file of a `.sharp` file the compiled file
    /// reads, or all zero.
    pub declarations_hash: [u8; 16],
}

/// A file a compiled file read, as it names it: no stamp, since the generation stamps each input once.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NamedInput {
    /// Workspace-relative, with `/` separators.
    pub path: Vec<u8>,
    /// Whether the compiled file reads it through its declarations, as `sharp_input_path` holds it.
    pub by_declarations: bool,
}

/// One declaration a check read, and the fingerprint of what it read. Its name is the interned `Word` the codebase
/// keeps, which orders and encodes as its bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct Read {
    pub name: Word,
    pub fingerprint: u64,
}

/// A `new` or an attribute of a named class, with the parameters its arguments fill.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct Construction {
    pub class: Word,
    /// How many arguments stand before the first named one.
    pub positional: u32,
    pub named: Vec<Word>,
    /// Whether an argument spreads a list, which fills as many parameters as the list holds.
    pub spread: bool,
}

/// What a file's check, and the extensions that analyzed it, read from other declarations. Only these enter the key,
/// so an edit that changes none of them leaves the compiled code's name unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Reads {
    /// Each declaration the check read through its signature, and each declaration an extension read in the analysis,
    /// for any file, with its ancestors, fingerprinted by codex's `DefSignatureNode::signature_hash`.
    pub signatures: Vec<Read>,
    /// Each method whose inferred return the check read, named `Class::method` and fingerprinted by the xxh3-64 of
    /// that return type's `TUnion::get_id()`.
    pub bodies: Vec<Read>,
    /// Each library method whose body the file inlines, named as the library names the form it inlined, `Class::method`
    /// or `Class::method#2` for the form of a call that leaves out its last arguments, and fingerprinted by the xxh3-64
    /// of the inlined form's bytes.
    pub inlined: Vec<Read>,
    /// Each set of names an extension listed in the analysis, for any file, since a hook may answer the file from a set
    /// it kept from another, fingerprinted by a hash of the names the set holds, so a name joining or leaving it changes
    /// the key. A method search is fingerprinted by the methods it finds with the fields it projects of them.
    pub listed: Vec<Read>,
    /// The function type of each method and lambda the file declares, as `Unit::function_types` gives them, since its
    /// effects come from the bodies it calls, in any file, fingerprinted by `function_type_fingerprint`.
    pub function_types: Vec<Read>,
}

/// The standard library a project's files compile against, as each generation's header names it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Library {
    /// The native fingerprint its `native.php` gives. All zero when the project holds no standard library.
    pub native_fingerprint: [u8; 16],
    /// The version Composer installed it at. Empty when Composer reports none.
    pub version: Vec<u8>,
}

/// The fields of a header that passed load checks 1 to 3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub abi: [u8; 16],
    pub key: [u8; 16],
    pub source_hash: [u8; 16],
    pub source_size: u64,
    pub declarations_hash: [u8; 16],
    /// Whether the file holds the tree the engine compiles to its code, as [`encode`] writes it.
    pub holds_tree: bool,
    /// Whether the file holds the code the engine compiled the tree to.
    pub holds_code: bool,
}

/// What a generation's header names: the build ID of the checker that wrote it, the standard library its files
/// compiled against, and how many of its inputs, listed first, every compiled file reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationHeader {
    pub checker: [u8; 16],
    pub library: Library,
    pub every_file_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatError {
    /// The file ends before its header does.
    TooShort,
    /// The file does not start with `SHARP_UNIT_MAGIC`.
    Magic,
    /// The file was written for a different `SHARP_UNIT_ABI`.
    Abi,
    /// The file's length differs from the length its header gives.
    Length,
    /// The file's tree or texts differ from the ones its header's `sections_hash` names.
    Sections,
}

/// The xxh3-128 of a source, as the header's `source_hash` stores it.
#[must_use]
pub fn source_hash(source: &[u8]) -> [u8; 16] {
    xxh3_128(source).to_be_bytes()
}

/// The checker a generation of the standard library names: the PHP# release `version` that ships it.
///
/// It stands in place of a build ID, since PHP# compiles the library once, at its release, and every `mago` of that
/// release on every platform keeps it.
#[must_use]
pub fn release_checker(version: &str) -> [u8; 16] {
    xxh3_128(&[b"release ".as_slice(), version.as_bytes()].concat()).to_be_bytes()
}

/// The name of the code a check compiles.
///
/// It is the hash of the magic, `SHARP_UNIT_ABI`, the source's hash and the reads. The order the reads come in never
/// changes it.
#[must_use]
pub fn key(source_hash: [u8; 16], reads: &Reads) -> [u8; 16] {
    key_of(&[&SHARP_UNIT_MAGIC, &SHARP_UNIT_ABI], source_hash, reads)
}

fn key_of(compiler: &[&[u8]], source_hash: [u8; 16], reads: &Reads) -> [u8; 16] {
    let mut hasher = Xxh3::new();
    for part in compiler {
        hasher.update(part);
    }
    hasher.update(&source_hash);

    for list in [&reads.signatures, &reads.bodies, &reads.inlined, &reads.listed, &reads.function_types] {
        let mut list: Vec<&Read> = list.iter().collect();
        list.sort();
        list.dedup();

        hasher.update(&size("reads", list.len()).to_le_bytes());
        for read in list {
            hasher.update(&size("a read's name", read.name.as_bytes().len()).to_le_bytes());
            hasher.update(read.name.as_bytes());
            hasher.update(&read.fingerprint.to_le_bytes());
        }
    }

    hasher.digest128().to_be_bytes()
}

/// The hash of the declarations of a file whose signature is `signature`.
///
/// It covers each top-level declaration's name and `signature_hash`, with each member's, in the order the file
/// declares them. A body edit leaves it as it was, and an edit of a name, a parameter, a type, a modifier, an
/// attribute or a constant's value changes it.
#[must_use]
pub fn declarations_hash(signature: &FileSignature) -> [u8; 16] {
    let mut hasher = Xxh3::new();
    for node in &signature.ast_nodes {
        hasher.update(&size("members", node.children.len()).to_le_bytes());
        for declaration in std::iter::once(node).chain(&node.children) {
            let name = declaration.name.as_bytes();
            hasher.update(&size("a declaration's name", name.len()).to_le_bytes());
            hasher.update(name);
            hasher.update(&declaration.signature_hash.to_le_bytes());
        }
    }

    hasher.digest128().to_be_bytes()
}

/// The bytes of the `.sharpc` file for `unit`, lowered from `source`, which read `inputs`.
///
/// Its header names `declarations_hash`, the hash of the source's declarations. The same arguments always give the
/// same bytes.
///
/// # Panics
///
/// Panics when a section holds more than a 32-bit size can say.
#[must_use]
pub fn encode(
    unit: &Unit,
    source: &[u8],
    key: [u8; 16],
    declarations_hash: [u8; 16],
    inputs: &[NamedInput],
) -> Vec<u8> {
    let header = sharp_unit_header {
        magic: SHARP_UNIT_MAGIC,
        abi: SHARP_UNIT_ABI,
        key,
        source_hash: source_hash(source),
        source_size: source.len() as u64,
        node_count: size("nodes", unit.nodes.len()),
        children_count: size("children", unit.children.len()),
        root: unit.root,
        texts_size: size("texts", unit.texts.len()),
        code_size: 0,
        input_count: 0,
        input_texts_size: 0,
        sections_hash: [0; 16],
        declarations_hash,
    };
    let mut code = Vec::with_capacity(code_length(&header) as usize);
    for node in &unit.nodes {
        code.extend_from_slice(&node_bytes(node));
    }
    for child in &unit.children {
        code.extend_from_slice(&child.to_le_bytes());
    }
    code.extend_from_slice(&unit.texts);

    assembled(header, &code, inputs)
}

/// The bytes of the compiled file `bytes` with `declarations_hash` and `inputs`, or none when it is no file this bridge
/// reads.
///
/// They are the bytes [`encode`] gives the unit `bytes` holds with them. A compile keeps the code of each file whose
/// key holds, and only the file's declarations hash and the paths of its inputs can differ from the compile that wrote
/// it.
#[must_use]
pub fn with_inputs(bytes: &[u8], declarations_hash: [u8; 16], inputs: &[NamedInput]) -> Option<Vec<u8>> {
    header(bytes).ok()?;
    let mut header = decode_header(&bytes[..size_of::<sharp_unit_header>()]);
    let code_at = size_of::<sharp_unit_header>() + size_of::<sharp_input_path>() * header.input_count as usize;
    let code = &bytes[code_at..code_at + code_length(&header) as usize];
    header.declarations_hash = declarations_hash;

    Some(assembled(header, code, inputs))
}

/// The compiled file `bytes` with `code` after its tree.
///
/// `bytes` holds the tree [`encode`] wrote, and `code` is what the engine compiled it to. None when `bytes` is no file
/// this bridge reads, holds no tree, or holds code already.
#[must_use]
pub fn with_code(bytes: &[u8], code: &[u8]) -> Option<Vec<u8>> {
    let held = header(bytes).ok()?;
    if !held.holds_tree || held.holds_code {
        return None;
    }
    let inputs = input_paths(bytes)?;
    let mut header = decode_header(&bytes[..size_of::<sharp_unit_header>()]);
    header.code_size = size("code", code.len());
    let tree_at = tree_start(&header);
    let mut sections = bytes[tree_at..tree_at + tree_length(&header) as usize].to_vec();
    sections.extend_from_slice(code);

    Some(assembled(header, &sections, &inputs))
}

/// The tree the compiled file `bytes` holds, its sections as [`encode`] wrote them, for the engine to compile, or none
/// when `bytes` is no file this bridge reads or holds no tree.
#[must_use]
pub fn tree(bytes: &[u8]) -> Option<&[u8]> {
    let held = header(bytes).ok()?;

    (held.holds_tree && !held.holds_code).then_some(bytes)
}

/// Whether the compiled files `left` and `right` hold the same tree, which the engine compiles to the same code whatever
/// their inputs are.
#[must_use]
pub fn have_one_tree(left: &[u8], right: &[u8]) -> bool {
    let sections = |bytes: &[u8]| {
        tree(bytes)?;
        let header = decode_header(&bytes[..size_of::<sharp_unit_header>()]);
        let start = tree_start(&header);

        Some((header.source_hash, header.root, start..start + tree_length(&header) as usize))
    };

    match (sections(left), sections(right)) {
        (Some((left_hash, left_root, left_tree)), Some((right_hash, right_root, right_tree))) => {
            (left_hash, left_root, &left[left_tree]) == (right_hash, right_root, &right[right_tree])
        }
        _ => false,
    }
}

/// The compiled file `bytes` with its engine code set to zero and its `sections_hash` stored anew, so it is a file this
/// bridge reads, or none when `bytes` is no file this bridge reads or holds no code.
///
/// The engine's code of one file differs between two processes in the words of its structures the compile left
/// uninitialized, which hold what the process's memory held, so two compiles of one file agree on this file alone.
#[must_use]
pub fn with_code_zeroed(bytes: &[u8]) -> Option<Vec<u8>> {
    header(bytes).ok()?;
    let header = decode_header(&bytes[..size_of::<sharp_unit_header>()]);
    if header.code_size == 0 {
        return None;
    }
    let start = tree_start(&header) + tree_length(&header) as usize;
    let mut zeroed = bytes.to_vec();
    zeroed[start..start + header.code_size as usize].fill(0);
    let sections_hash = sections_hash(&zeroed);
    put(&mut zeroed, offset_of!(sharp_unit_header, sections_hash), &sections_hash);

    Some(zeroed)
}

/// The file whose header is `header`, whose tree and texts are `code`, and whose inputs are `inputs`: the header, the
/// inputs' entries, `code`, then the texts of the inputs' paths.
fn assembled(mut header: sharp_unit_header, code: &[u8], inputs: &[NamedInput]) -> Vec<u8> {
    let mut texts = Vec::new();
    let entries: Vec<sharp_input_path> = inputs
        .iter()
        .map(|input| sharp_input_path {
            path: store_text(&mut texts, &input.path),
            by_declarations: u32::from(input.by_declarations),
            reserved: 0,
        })
        .collect();
    header.input_count = size("inputs", entries.len());
    header.input_texts_size = size("input texts", texts.len());
    let mut bytes = Vec::with_capacity(length(&header) as usize);
    bytes.extend_from_slice(&header_bytes(&header));
    for entry in &entries {
        bytes.extend_from_slice(&input_path_bytes(entry));
    }
    bytes.extend_from_slice(code);
    bytes.extend_from_slice(&texts);
    let sections_hash = sections_hash(&bytes);
    put(&mut bytes, offset_of!(sharp_unit_header, sections_hash), &sections_hash);

    bytes
}

/// Each of `inputs` as a generation's inputs table holds it, its path stored in `texts`.
fn stored_inputs(texts: &mut Vec<u8>, inputs: &[Input]) -> Vec<sharp_input> {
    inputs
        .iter()
        .map(|input| sharp_input {
            path: store_text(texts, &input.path),
            size: input.size,
            mtime_ns: input.mtime_ns,
            hash: input.hash,
            declarations_hash: input.declarations_hash,
        })
        .collect()
}

/// The xxh3-128 of every byte of the compiled file `bytes` after its header, as the header's `sections_hash` stores it.
fn sections_hash(bytes: &[u8]) -> [u8; 16] {
    xxh3_128(&bytes[size_of::<sharp_unit_header>()..]).to_be_bytes()
}

/// Reads the header of a `.sharpc` file, after load checks 1 to 3.
///
/// The magic and the ABI match this bridge's, the file's length is the length its header gives, and the sections
/// after the header hash to its `sections_hash`.
///
/// # Errors
///
/// Returns the first check the file fails.
pub fn header(bytes: &[u8]) -> Result<Header, FormatError> {
    let Some(fixed) = bytes.get(..size_of::<sharp_unit_header>()) else {
        return Err(FormatError::TooShort);
    };
    if fixed[..SHARP_UNIT_MAGIC.len()] != SHARP_UNIT_MAGIC {
        return Err(FormatError::Magic);
    }
    let header = decode_header(fixed);
    if header.abi != SHARP_UNIT_ABI {
        return Err(FormatError::Abi);
    }
    if bytes.len() as u64 != length(&header) {
        return Err(FormatError::Length);
    }
    if sections_hash(bytes) != header.sections_hash {
        return Err(FormatError::Sections);
    }

    Ok(Header::of(&header))
}

/// The fields of `fixed`, the first bytes of a compiled file, as many as its header holds, whose magic is the bridge's.
fn decode_header(fixed: &[u8]) -> sharp_unit_header {
    let hash = |offset: usize| -> [u8; 16] {
        let mut hash = [0; 16];
        hash.copy_from_slice(&fixed[offset..offset + 16]);
        hash
    };
    let word = |offset: usize| -> u32 {
        let mut word = [0; 4];
        word.copy_from_slice(&fixed[offset..offset + 4]);
        u32::from_le_bytes(word)
    };
    let mut source_size = [0; 8];
    source_size.copy_from_slice(&fixed[offset_of!(sharp_unit_header, source_size)..][..8]);

    sharp_unit_header {
        magic: SHARP_UNIT_MAGIC,
        abi: hash(offset_of!(sharp_unit_header, abi)),
        key: hash(offset_of!(sharp_unit_header, key)),
        source_hash: hash(offset_of!(sharp_unit_header, source_hash)),
        source_size: u64::from_le_bytes(source_size),
        node_count: word(offset_of!(sharp_unit_header, node_count)),
        children_count: word(offset_of!(sharp_unit_header, children_count)),
        root: word(offset_of!(sharp_unit_header, root)),
        texts_size: word(offset_of!(sharp_unit_header, texts_size)),
        code_size: word(offset_of!(sharp_unit_header, code_size)),
        input_count: word(offset_of!(sharp_unit_header, input_count)),
        input_texts_size: word(offset_of!(sharp_unit_header, input_texts_size)),
        sections_hash: hash(offset_of!(sharp_unit_header, sections_hash)),
        declarations_hash: hash(offset_of!(sharp_unit_header, declarations_hash)),
    }
}

impl Header {
    /// The fields of `header` a reader uses.
    fn of(header: &sharp_unit_header) -> Self {
        Self {
            abi: header.abi,
            key: header.key,
            source_hash: header.source_hash,
            source_size: header.source_size,
            declarations_hash: header.declarations_hash,
            holds_tree: header.node_count != 0,
            holds_code: header.code_size != 0,
        }
    }
}

/// The stamps of one run, each input's and each folder's taken once and shared by every compiled file it checks.
///
/// The loader's bytes stamp every file the run loaded, as [`loaded_stamp`] gives it, so the run reads no loaded file
/// again. [`Stamps::load`] fixes those stamps once the load ends, before the run checks any file in parallel, so they
/// are read with no lock. Each other input's [`Stamps::stamp`], the declarations hash each input's compiled file names,
/// and the names in each folder such an input is in, are taken the first time the run asks for them, as salsa reads
/// each input once per revision. A run makes a table of its own, so it sees each file as it is when the run first reads
/// it, and no table is kept after its run.
pub struct Stamps {
    /// The root the inputs' paths are under.
    root: PathBuf,
    /// Whether a stamp holds its file's modification time, which only the checkout the run is in shares.
    timed: bool,
    /// The [`newest_generation`] of the root's `.sharp` folder, which holds the compiled files the run reads, as the run
    /// started or as [`Stamps::read_generation_again`] last found it.
    generation: Mutex<PathBuf>,
    /// The stamp of each file the run loaded, by its path, once the load ends.
    loaded: OnceLock<HashMap<Vec<u8>, Input>>,
    /// Each folder the run's walk listed, once the walk ends.
    listed: OnceLock<ListedFolders>,
    /// The stamp of each other input path the run asked for, taken from the disk.
    taken: Mutex<HashMap<Vec<u8>, Option<Input>>>,
    /// The status each of those files had before the run read it.
    statuses: Mutex<HashMap<Vec<u8>, Status>>,
    /// The declarations hash the compiled file of each input path the run asked for names.
    declarations: Mutex<HashMap<Vec<u8>, [u8; 16]>>,
    /// The names in each folder the run looked in, or none for a folder that is not there.
    folders: Mutex<HashMap<PathBuf, Option<Arc<HashSet<OsString>>>>>,
}

impl Stamps {
    /// A run's table of the inputs under `root`, which holds no loaded file until [`Stamps::load`].
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            timed: true,
            generation: Mutex::new(newest_generation(&root.join(COMPILED_FOLDER))),
            loaded: OnceLock::new(),
            listed: OnceLock::new(),
            taken: Mutex::default(),
            statuses: Mutex::default(),
            declarations: Mutex::default(),
            folders: Mutex::default(),
        }
    }

    /// The table with each modification time at zero, so what it stamps is the same in every checkout of one source.
    /// The engine then hashes each such input once in a process, to see that it holds.
    #[must_use]
    pub fn untimed(mut self) -> Self {
        self.timed = false;

        self
    }

    /// `input` as this table keeps it.
    fn kept(&self, mut input: Input) -> Input {
        if !self.timed {
            input.mtime_ns = 0;
        }

        input
    }

    /// Takes the [`loaded_stamp`] of each of the run's `files` that has one, under its name, once the run's load ends.
    /// The table takes the files of its first load, so a run loads it once.
    pub fn load(&self, files: impl IntoIterator<Item = impl Borrow<File>>) {
        self.loaded.get_or_init(|| {
            files
                .into_iter()
                .filter_map(|file| loaded_stamp(file.borrow()))
                .map(|input| (input.path.clone(), self.kept(input)))
                .collect()
        });
    }

    /// Takes the `folders` the run's walk listed, so an input that is in none of them is known to be absent without a
    /// look at the disk, as most absent inputs of a compile are. The table takes the folders of its first walk.
    pub fn list(&self, folders: &ListedFolders) {
        self.listed.get_or_init(|| folders.clone());
    }

    /// The entries of `folder` as the run's walk listed them, or none when it didn't.
    fn listed_folder(&self, folder: &Path) -> Option<&ListedFolder> {
        self.listed.get()?.get(folder.to_str()?)
    }

    /// Whether the run's walk read the folder of the file at `path` and found no entry of its name there, in any case: a
    /// disk that ignores case holds a file under each of them.
    #[must_use]
    pub fn is_unlisted(&self, path: &[u8]) -> bool {
        let Some((folder, name)) = std::str::from_utf8(path).ok().and_then(|path| path.rsplit_once('/')) else {
            return false;
        };
        let folder = self.root.join(folder);

        self.listed_folder(&folder).filter(|_| name.is_ascii()).is_some_and(|folder| {
            !folder.entries().iter().any(|(entry, _)| entry.eq_ignore_ascii_case(name) || !entry.is_ascii())
        })
    }

    /// The root the inputs' paths are under.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The [`newest_generation`] of the root's `.sharp` folder, which holds the compiled files the run reads.
    #[must_use]
    pub fn generation(&self) -> PathBuf {
        self.generation.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Finds the [`newest_generation`] again, once the run holds the write lock another run's compile may have
    /// published a newer one under.
    pub fn read_generation_again(&self) {
        *self.generation.lock().unwrap_or_else(PoisonError::into_inner) =
            newest_generation(&self.root.join(COMPILED_FOLDER));
    }

    /// The size, modification time and hash of the file at `path`, or none when no file of exactly that name is there,
    /// taken once in the run.
    ///
    /// A path is under the root, or absolute for a file outside it, as one an includes folder that is a symlink
    /// reaches, and the engine reads it the same way.
    ///
    /// A path whose last segment is [`SOURCE_LISTING`] gets the stamp of its folder's listing, which a missing folder
    /// gives empty.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the file or the folder, other than its absence.
    pub fn stamp(&self, path: &[u8]) -> Result<Option<Input>, DatabaseError> {
        if let Some(loaded) = self.loaded.get().and_then(|loaded| loaded.get(path)) {
            return Ok(Some(loaded.clone()));
        }
        if let Some(stamped) = self.taken.lock().unwrap_or_else(PoisonError::into_inner).get(path) {
            return Ok(stamped.clone());
        }
        let mut status = None;
        let stamped = stamp_in(
            &self.root,
            path,
            &|folder| self.listed_folder(folder),
            &|full| self.folder_holds_name(full),
            &mut status,
        )?
        .map(|input| self.kept(input));
        // What each lock takes is made before it, so the threads that stamp at once wait for an insert alone.
        if let Some(status) = status {
            let path = path.to_vec();
            self.statuses.lock().unwrap_or_else(PoisonError::into_inner).insert(path, status);
        }
        let (path, taken) = (path.to_vec(), stamped.clone());
        self.taken.lock().unwrap_or_else(PoisonError::into_inner).insert(path, taken);

        Ok(stamped)
    }

    /// The status each file the run stamped from the disk had before it was read, by its path, for a later run's
    /// [`Self::take_unchanged`].
    #[must_use]
    pub fn statuses(&self) -> HashMap<Vec<u8>, Status> {
        self.statuses.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Takes the hash an earlier run read of the file at `path`, whose status was `status` before, as its stamp in this
    /// run, when the file still has that status. The run then reads it only when something needs its bytes, as git reads
    /// a file only when its status differs from the one in its index.
    pub fn take_unchanged(&self, path: &[u8], status: Status, hash: [u8; 16]) {
        let full = self.root.join(String::from_utf8_lossy(path).as_ref());
        let is_unchanged = std::fs::metadata(&full).is_ok_and(|now| now.is_file() && Status::of(&now) == status);
        if !is_unchanged || !self.folder_holds_name(&full).unwrap_or(false) {
            return;
        }
        let Status(size, modified, ..) = status;
        let input = self.kept(file_stamp(path, size, hash, modified));
        self.taken.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_vec(), Some(input));
        self.statuses.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_vec(), status);
    }

    /// The `declarations_hash` the compiled file of the input at `path` names, as [`compiled_declarations`] reads it,
    /// read once in the run, as the input's stamp is.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the compiled file, other than its absence.
    pub fn declarations(&self, path: &[u8]) -> Result<[u8; 16], DatabaseError> {
        if let Some(declarations) = self.declarations.lock().unwrap_or_else(PoisonError::into_inner).get(path) {
            return Ok(*declarations);
        }
        let declarations = compiled_declarations(&self.generation(), &self.root, path)?;
        self.declarations.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_vec(), declarations);

        Ok(declarations)
    }

    /// Whether the folder of the file at `full` holds a file of exactly its name, from the folder's names, listed once
    /// in the run.
    fn folder_holds_name(&self, full: &Path) -> Result<bool, DatabaseError> {
        let folder = full.parent().unwrap_or(full);
        let listed = self.folders.lock().unwrap_or_else(PoisonError::into_inner).get(folder).cloned();
        let names = match listed {
            Some(names) => names,
            None => {
                let names = folder_names(folder)?.map(Arc::new);
                self.folders.lock().unwrap_or_else(PoisonError::into_inner).insert(folder.to_path_buf(), names.clone());
                names
            }
        };

        Ok(names.is_some_and(|names| holds(&names, full)))
    }
}

/// The [`Stamps::stamp`] of the input at `path` under `root`, and the status of its file before it was read in `status`,
/// with `listed_folder` giving each folder the run's walk listed, and `folder_holds_name` saying whether the folder of a
/// file holds a file of exactly its name.
fn stamp_in<'listed>(
    root: &Path,
    path: &[u8],
    listed_folder: &dyn Fn(&Path) -> Option<&'listed ListedFolder>,
    folder_holds_name: &dyn Fn(&Path) -> Result<bool, DatabaseError>,
    status: &mut Option<Status>,
) -> Result<Option<Input>, DatabaseError> {
    if let Some(folder) = path.strip_suffix(SOURCE_LISTING.as_bytes())
        && (folder.is_empty() || folder.ends_with(b"/"))
    {
        let folder = root.join(String::from_utf8_lossy(folder.strip_suffix(b"/").unwrap_or(folder)).as_ref());
        let listing = match listed_folder(&folder) {
            Some(listed) => {
                let entries = listed.entries().iter().map(|(name, kind)| (name.clone().into_bytes(), *kind));

                listing_of(&folder, entries)
            }
            None => source_listing(&folder)?,
        };

        return Ok(Some(Input {
            path: path.to_vec(),
            size: listing.len() as u64,
            mtime_ns: 0,
            hash: source_hash(&listing),
            declarations_hash: [0; 16],
        }));
    }

    let full = root.join(String::from_utf8_lossy(path).as_ref());
    // A path no file is at under its name in any case is absent, which a look at the path says without listing the
    // folder, as most of a compile's absent inputs are, a folder's `Module.sharp` among them. The same look gives the
    // modification time, taken before the contents. A write between the two leaves a stamp whose time is older than the
    // file's, so the engine hashes the file instead of trusting the time and size.
    let metadata = std::fs::metadata(&full);
    if metadata.as_ref().is_err_and(|error| error.kind() == io::ErrorKind::NotFound) || !folder_holds_name(&full)? {
        return Ok(None);
    }
    if metadata.as_ref().is_ok_and(Metadata::is_dir) {
        let listing = folder_listing(&full)?;

        return Ok(Some(file_stamp(path, listing.len() as u64, source_hash(&listing), 0)));
    }
    *status = metadata.as_ref().ok().filter(|metadata| metadata.is_file()).map(Status::of);
    let read =
        metadata.and_then(|metadata| metadata.modified()).and_then(|modified| Ok((std::fs::read(&full)?, modified)));
    let (contents, modified) = match read {
        Ok(read) => read,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(DatabaseError::io(IOAction::ReadFile, &full, error)),
    };

    Ok(Some(file_stamp(path, contents.len() as u64, source_hash(&contents), nanos_since_epoch(modified))))
}

/// The stamp [`Stamps::stamp`] gives `file` at its name, from the bytes the loader read or the hash it took from a record.
///
/// It takes the modification time the loader took just before the read, so the compile stamps the bytes its analysis
/// read without reading the file again. None when `file` has no modification time, as a file no walk listed.
#[must_use]
pub fn loaded_stamp(file: &File) -> Option<Input> {
    file.modified_ns.map(|mtime_ns| file_stamp(&file.name, u64::from(file.size), file.source_hash(), mtime_ns))
}

/// The stamp of the file at `path` of `size` bytes that hash to `hash`, modified at `mtime_ns`.
fn file_stamp(path: &[u8], size: u64, hash: [u8; 16], mtime_ns: i64) -> Input {
    Input { path: path.to_vec(), size, mtime_ns, hash, declarations_hash: [0; 16] }
}

/// Whether `names`, the names in the folder of the file at `full`, hold exactly its name, case included. A disk that
/// ignores case, as macOS's does by default, opens `environment.php` for `Environment.php`. Linux does not, so a file
/// is there only under its exact name, and a compile on either disk stamps the same inputs, as the engine's
/// `sharp_folder_holds_name` reads them.
fn holds(names: &HashSet<OsString>, full: &Path) -> bool {
    full.file_name().is_some_and(|name| names.contains(name))
}

/// The names in `folder`, or none when the folder is not there, which holds nothing.
fn folder_names(folder: &Path) -> Result<Option<HashSet<OsString>>, DatabaseError> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(DatabaseError::io(IOAction::OpenFolder, folder, error)),
    };
    let mut names = HashSet::new();
    for entry in entries {
        names.insert(entry.map_err(|error| DatabaseError::io(IOAction::WalkFolder, folder, error))?.file_name());
    }

    Ok(Some(names))
}

/// Every entry of `folder`, sorted by name, each with its kind, which a folder an input names is stamped by: a folder, any
/// other entry, or a link to a path that is gone. A missing folder lists nothing.
fn folder_listing(folder: &Path) -> Result<Vec<u8>, DatabaseError> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(DatabaseError::io(IOAction::OpenFolder, folder, error)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| DatabaseError::io(IOAction::WalkFolder, folder, error))?;
        let kind = match entry.file_type() {
            Ok(kind) if !kind.is_symlink() => Some(kind),
            _ => std::fs::metadata(entry.path()).ok().map(|metadata| metadata.file_type()),
        };
        let mut name = entry.file_name().into_encoded_bytes();
        name.push(match kind {
            Some(kind) if kind.is_dir() => b'/',
            Some(_) => b' ',
            None => b'?',
        });
        names.push(name);
    }
    names.sort_unstable();

    Ok(names.into_iter().flat_map(|name| name.into_iter().chain(std::iter::once(b'\n'))).collect())
}

/// The listing of `folder` that [`SOURCE_LISTING`] stamps.
fn source_listing(folder: &Path) -> Result<Vec<u8>, DatabaseError> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(DatabaseError::io(IOAction::OpenFolder, folder, error)),
    };
    let mut named = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| DatabaseError::io(IOAction::WalkFolder, folder, error))?;
        let kind = match entry.file_type() {
            Ok(kind) if kind.is_dir() => EntryKind::Folder,
            Ok(kind) if !kind.is_symlink() => EntryKind::File,
            _ => EntryKind::Link,
        };
        named.push((entry.file_name().into_encoded_bytes(), kind));
    }

    Ok(listing_of(folder, named))
}

/// The listing [`source_listing`] gives of `folder`, whose entries are `entries`. A link is what its target is, and one
/// whose target is gone is neither, as the loader and the engine skip it.
fn listing_of(folder: &Path, entries: impl IntoIterator<Item = (Vec<u8>, EntryKind)>) -> Vec<u8> {
    let mut names = Vec::new();
    for (mut name, kind) in entries {
        let source = is_sharp_name(&name) && name.len() > b".sharp".len();
        let namespace = name.first().is_some_and(u8::is_ascii_uppercase);
        if !source && !namespace {
            continue;
        }
        let is_folder = match kind {
            EntryKind::Folder => true,
            EntryKind::File => false,
            EntryKind::Link => match std::fs::metadata(folder.join(String::from_utf8_lossy(&name).as_ref())) {
                Ok(metadata) => metadata.is_dir(),
                Err(_) => continue,
            },
        };
        if source && !is_folder {
            names.push(name);
        } else if is_folder && namespace {
            name.push(b'/');
            names.push(name);
        }
    }
    names.sort_unstable();

    names.into_iter().flat_map(|name| name.into_iter().chain(std::iter::once(b'\n'))).collect()
}

/// Where the compiled file of `source` lives, or none when `source` is a link to a file outside `root`.
///
/// The compiled file sits in `generation`, a generation of the `.sharp` folder at the canonical `root`, at the real
/// path of `source` relative to `root`, with `.sharp` replaced by `.sharpc`. A source gone since the run read it, as one
/// deleted or moved while the run analyzed it, has no real path, so its compiled file sits at its own path, a stale
/// input the next run picks up.
///
/// # Errors
///
/// Returns the error of resolving the real path of `source`, other than its absence.
pub fn compiled_path(generation: &Path, root: &Path, source: &Path) -> Result<Option<PathBuf>, DatabaseError> {
    let real = match source.canonicalize() {
        Ok(real) => real,
        Err(error) if error.kind() == io::ErrorKind::NotFound => source.to_path_buf(),
        Err(error) => return Err(DatabaseError::io(IOAction::ResolvePath, source, error)),
    };

    Ok(compiled_path_of_real(generation, root, &real))
}

/// Where the compiled file of the source whose real path is `real` lives, or none when `real` is outside `root`.
///
/// It is where [`compiled_path`] places it. A run that resolved each source's real path when it found the file, as the
/// walk of its load does, takes the compiled file's path from that real path.
#[must_use]
pub fn compiled_path_of_real(generation: &Path, root: &Path, real: &Path) -> Option<PathBuf> {
    real.strip_prefix(root).ok().map(|relative| generation.join(relative).with_extension("sharpc"))
}

/// Returns `true` when the compiled file `bytes` cannot stand for the code whose key is `key` any more.
///
/// It is no compiled file this bridge reads, or it names another key.
///
/// The key hashes the source and the fingerprint of each declaration its check read, as [`key`] gives it, so a compile
/// that computes `key` from the fingerprints of the reads the file's last check named keeps the file while none of
/// them changed, whatever else an edit changed.
#[must_use]
pub fn is_stale(bytes: &[u8], key: [u8; 16]) -> bool {
    header(bytes).ok().is_none_or(|header| header.key != key)
}

/// Returns `true` when one of `inputs`, the inputs a compiled file records, changed.
///
/// An input under the root of `stamps` changed when it differs from the stamp the run's `stamps` give it, as the engine
/// checks a compiled file's inputs before it runs one, whichever checker build wrote it: when its size or hash changed,
/// when it is gone, or when a file appeared where it was absent. An input that names a `declarations_hash` stays
/// current while its file is there and the compiled file of that file, in the `.sharp` folder at the root, names the
/// same hash.
///
/// # Errors
///
/// Returns the error of reading an input or the compiled file of one.
pub fn inputs_changed(stamps: &Stamps, inputs: &[Input]) -> Result<bool, DatabaseError> {
    for input in inputs {
        let stamped = stamps.stamp(&input.path)?;
        let current = match &stamped {
            Some(stamped) => (stamped.size, stamped.hash),
            None => (0, [0; 16]),
        };
        if current == (input.size, input.hash) {
            continue;
        }
        if stamped.is_none()
            || input.declarations_hash == [0; 16]
            || stamps.declarations(&input.path)? != input.declarations_hash
        {
            return Ok(true);
        }
    }

    Ok(false)
}

/// The inputs the compiled file `bytes` read, or none when it is no compiled file this bridge reads or an input's path
/// doesn't fit in its texts.
#[must_use]
pub fn input_paths(bytes: &[u8]) -> Option<Vec<NamedInput>> {
    header(bytes).ok()?;
    let header = decode_header(&bytes[..size_of::<sharp_unit_header>()]);
    let table = size_of::<sharp_unit_header>()
        ..size_of::<sharp_unit_header>() + size_of::<sharp_input_path>() * header.input_count as usize;
    let texts = &bytes[bytes.len() - header.input_texts_size as usize..];

    bytes[table]
        .chunks_exact(size_of::<sharp_input_path>())
        .map(|entry| {
            let word =
                |offset: usize| u32::from_le_bytes(entry[offset..offset + 4].try_into().unwrap_or_default()) as usize;
            let path_at = offset_of!(sharp_input_path, path);
            let start = word(path_at + offset_of!(sharp_str, offset));
            let path = texts.get(start..start + word(path_at + offset_of!(sharp_str, len)))?;

            Some(NamedInput {
                path: path.to_vec(),
                by_declarations: word(offset_of!(sharp_input_path, by_declarations)) == 1,
            })
        })
        .collect()
}

/// The inputs of the inputs table `table`, whose paths are in `texts`, which starts at the offset `base` of the
/// file's texts. None when a path doesn't fit in `texts`.
fn decode_inputs(table: &[u8], texts: &[u8], base: usize) -> Option<Vec<Input>> {
    table
        .chunks_exact(size_of::<sharp_input>())
        .map(|input| {
            let word =
                |offset: usize| u32::from_le_bytes(input[offset..offset + 4].try_into().unwrap_or_default()) as usize;
            let path_at = offset_of!(sharp_input, path);
            let start = word(path_at + offset_of!(sharp_str, offset)).checked_sub(base)?;
            let path = texts.get(start..start + word(path_at + offset_of!(sharp_str, len)))?;
            let hash = |offset: usize| -> [u8; 16] { input[offset..offset + 16].try_into().unwrap_or_default() };
            Some(Input {
                path: path.to_vec(),
                size: u64::from_le_bytes(input[offset_of!(sharp_input, size)..][..8].try_into().unwrap_or_default()),
                mtime_ns: i64::from_le_bytes(
                    input[offset_of!(sharp_input, mtime_ns)..][..8].try_into().unwrap_or_default(),
                ),
                hash: hash(offset_of!(sharp_input, hash)),
                declarations_hash: hash(offset_of!(sharp_input, declarations_hash)),
            })
        })
        .collect()
}

/// The bytes of a generation's [`GENERATION_INPUTS`] file, which lists `every_file`, the inputs every compiled file
/// reads beside its own, in path order, then each other of its unique `inputs`.
///
/// Its header names `checker`, the build ID of the checker that wrote the generation, `library`, the standard library
/// its files compiled against, and how many inputs `every_file` holds. The table of the inputs follows, the other
/// inputs in byte order of their fields, then the texts: the library's version and the inputs' paths.
///
/// # Panics
///
/// Panics when a section holds more than a 32-bit size can say.
#[must_use]
pub fn generation_inputs(
    mut every_file: Vec<Input>,
    mut inputs: Vec<Input>,
    checker: [u8; 16],
    library: &Library,
) -> Vec<u8> {
    every_file.sort_by(|a, b| a.path.cmp(&b.path));
    every_file.dedup();
    inputs.retain(|input| !every_file.contains(input));
    let declared = |input: &Input| input.declarations_hash != [0; 16];
    inputs.sort_by(|a, b| (&a.path, declared(a)).cmp(&(&b.path, declared(b))));
    inputs.dedup_by(|a, b| a.path == b.path && declared(a) == declared(b));
    let every_file_count = size("every-file inputs", every_file.len());
    every_file.extend(inputs);
    let inputs = every_file;
    let mut texts = Vec::new();
    let library_version = store_text(&mut texts, &library.version);
    let inputs = stored_inputs(&mut texts, &inputs);
    let header = sharp_generation_header {
        magic: SHARP_UNIT_MAGIC,
        abi: SHARP_UNIT_ABI,
        checker,
        native_fingerprint: library.native_fingerprint,
        library_version,
        input_count: size("inputs", inputs.len()),
        texts_size: size("texts", texts.len()),
        every_file_count,
    };
    let mut bytes = vec![0; size_of::<sharp_generation_header>()];
    put(&mut bytes, offset_of!(sharp_generation_header, magic), &header.magic);
    put(&mut bytes, offset_of!(sharp_generation_header, abi), &header.abi);
    put(&mut bytes, offset_of!(sharp_generation_header, checker), &header.checker);
    put(&mut bytes, offset_of!(sharp_generation_header, native_fingerprint), &header.native_fingerprint);
    put_text(&mut bytes, offset_of!(sharp_generation_header, library_version), header.library_version);
    put(&mut bytes, offset_of!(sharp_generation_header, input_count), &header.input_count.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_generation_header, texts_size), &header.texts_size.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_generation_header, every_file_count), &header.every_file_count.to_le_bytes());
    for input in &inputs {
        bytes.extend_from_slice(&input_bytes(input));
    }
    bytes.extend_from_slice(&texts);

    bytes
}

/// The header of the generation [`GENERATION_INPUTS`] file `bytes`, with the inputs it lists.
///
/// None when it is no such file this bridge reads: its magic or its ABI differs, its length isn't the one its header
/// gives, or its library version or an input's path doesn't fit in its texts.
#[must_use]
pub fn generation_header(bytes: &[u8]) -> Option<(GenerationHeader, Vec<Input>)> {
    let fixed = bytes.get(..size_of::<sharp_generation_header>())?;
    let hash = |offset: usize| -> [u8; 16] { fixed[offset..offset + 16].try_into().unwrap_or_default() };
    let word = |offset: usize| u32::from_le_bytes(fixed[offset..offset + 4].try_into().unwrap_or_default()) as usize;
    if fixed[..SHARP_UNIT_MAGIC.len()] != SHARP_UNIT_MAGIC
        || hash(offset_of!(sharp_generation_header, abi)) != SHARP_UNIT_ABI
    {
        return None;
    }
    let count = word(offset_of!(sharp_generation_header, input_count));
    let texts_size = word(offset_of!(sharp_generation_header, texts_size));
    let table =
        size_of::<sharp_generation_header>()..size_of::<sharp_generation_header>() + size_of::<sharp_input>() * count;
    if bytes.len() != table.end + texts_size {
        return None;
    }
    let texts = &bytes[table.end..];
    let version_at = offset_of!(sharp_generation_header, library_version);
    let version_start = word(version_at + offset_of!(sharp_str, offset));
    let version = texts.get(version_start..version_start + word(version_at + offset_of!(sharp_str, len)))?;
    let inputs = decode_inputs(&bytes[table], texts, 0)?;
    let every_file_count = word(offset_of!(sharp_generation_header, every_file_count));
    if every_file_count > inputs.len() {
        return None;
    }
    let library = Library {
        native_fingerprint: hash(offset_of!(sharp_generation_header, native_fingerprint)),
        version: version.to_vec(),
    };

    let checker = hash(offset_of!(sharp_generation_header, checker));

    Some((GenerationHeader { checker, library, every_file_count: every_file_count as u32 }, inputs))
}

/// The `declarations_hash` the compiled file of the source `path`, under `root`, in `generation` names, or all zero when it has no
/// compiled file this bridge reads, as the engine reads it from the header alone.
fn compiled_declarations(generation: &Path, root: &Path, path: &[u8]) -> Result<[u8; 16], DatabaseError> {
    let Some(compiled) = compiled_path(generation, root, &root.join(String::from_utf8_lossy(path).as_ref()))? else {
        return Ok([0; 16]);
    };
    let relative = compiled.strip_prefix(generation).unwrap_or(&compiled);
    let bytes = sharp::generation_file(generation, relative)
        .map_err(|error| DatabaseError::io(IOAction::ReadFile, &compiled, error))?;

    Ok(bytes.and_then(|bytes| header(&bytes).ok().map(|header| header.declarations_hash)).unwrap_or([0; 16]))
}

/// The length of the file `header` describes.
fn length(header: &sharp_unit_header) -> u64 {
    size_of::<sharp_unit_header>() as u64
        + size_of::<sharp_input_path>() as u64 * u64::from(header.input_count)
        + code_length(header)
        + u64::from(header.input_texts_size)
}

/// The length of the tree, the texts and the code of the file `header` describes.
fn code_length(header: &sharp_unit_header) -> u64 {
    tree_length(header) + u64::from(header.code_size)
}

/// The length of the tree and its texts of the file `header` describes.
fn tree_length(header: &sharp_unit_header) -> u64 {
    size_of::<sharp_node>() as u64 * u64::from(header.node_count)
        + size_of::<u32>() as u64 * u64::from(header.children_count)
        + u64::from(header.texts_size)
}

/// Where the tree starts in the file `header` describes: after the header and the entries of its inputs.
fn tree_start(header: &sharp_unit_header) -> usize {
    size_of::<sharp_unit_header>() + size_of::<sharp_input_path>() * header.input_count as usize
}

/// A section's size, which the header stores in 32 bits.
fn size(section: &str, size: usize) -> u32 {
    u32::try_from(size).unwrap_or_else(|_| panic!("{size} {section} exceed the 32-bit size a compiled file stores"))
}

fn header_bytes(header: &sharp_unit_header) -> [u8; size_of::<sharp_unit_header>()] {
    let mut bytes = [0; size_of::<sharp_unit_header>()];
    put(&mut bytes, offset_of!(sharp_unit_header, magic), &header.magic);
    put(&mut bytes, offset_of!(sharp_unit_header, abi), &header.abi);
    put(&mut bytes, offset_of!(sharp_unit_header, key), &header.key);
    put(&mut bytes, offset_of!(sharp_unit_header, source_hash), &header.source_hash);
    put(&mut bytes, offset_of!(sharp_unit_header, source_size), &header.source_size.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_unit_header, node_count), &header.node_count.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_unit_header, children_count), &header.children_count.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_unit_header, root), &header.root.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_unit_header, texts_size), &header.texts_size.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_unit_header, code_size), &header.code_size.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_unit_header, input_count), &header.input_count.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_unit_header, input_texts_size), &header.input_texts_size.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_unit_header, sections_hash), &header.sections_hash);
    put(&mut bytes, offset_of!(sharp_unit_header, declarations_hash), &header.declarations_hash);

    bytes
}

fn input_path_bytes(input: &sharp_input_path) -> [u8; size_of::<sharp_input_path>()] {
    let mut bytes = [0; size_of::<sharp_input_path>()];
    put_text(&mut bytes, offset_of!(sharp_input_path, path), input.path);
    put(&mut bytes, offset_of!(sharp_input_path, by_declarations), &input.by_declarations.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_input_path, reserved), &input.reserved.to_le_bytes());

    bytes
}

fn input_bytes(input: &sharp_input) -> [u8; size_of::<sharp_input>()] {
    let mut bytes = [0; size_of::<sharp_input>()];
    put_text(&mut bytes, offset_of!(sharp_input, path), input.path);
    put(&mut bytes, offset_of!(sharp_input, size), &input.size.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_input, mtime_ns), &input.mtime_ns.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_input, hash), &input.hash);
    put(&mut bytes, offset_of!(sharp_input, declarations_hash), &input.declarations_hash);

    bytes
}

/// A node's fields at their offsets, with its padding zero.
/// The xxh3-64 of an inline form's nodes, children and texts, each written as `encode` writes them.
pub(crate) fn form_fingerprint(nodes: &[sharp_node], children: &[u32], texts: &[u8]) -> u64 {
    let mut hasher = Xxh3::new();
    for node in nodes {
        hasher.update(&node_bytes(node));
    }
    for child in children {
        hasher.update(&child.to_le_bytes());
    }
    hasher.update(texts);

    hasher.digest()
}

fn node_bytes(node: &sharp_node) -> [u8; size_of::<sharp_node>()] {
    let mut bytes = [0; size_of::<sharp_node>()];
    put(&mut bytes, offset_of!(sharp_node, kind), &(node.kind as u16).to_le_bytes());
    put(&mut bytes, offset_of!(sharp_node, attr), &node.attr.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_node, line), &node.line.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_node, end_line), &node.end_line.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_node, first_child), &node.first_child.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_node, child_count), &node.child_count.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_node, value), &[node.value as u8]);
    put(&mut bytes, offset_of!(sharp_node, long_value), &node.long_value.to_le_bytes());
    put(&mut bytes, offset_of!(sharp_node, double_value), &node.double_value.to_le_bytes());
    put_text(&mut bytes, offset_of!(sharp_node, text), node.text);

    bytes
}

fn put_text(bytes: &mut [u8], offset: usize, text: sharp_str) {
    put(bytes, offset + offset_of!(sharp_str, offset), &text.offset.to_le_bytes());
    put(bytes, offset + offset_of!(sharp_str, len), &text.len.to_le_bytes());
}

fn put(bytes: &mut [u8], offset: usize, field: &[u8]) {
    bytes[offset..offset + field.len()].copy_from_slice(field);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_changes_with_each_part_of_the_compiler() {
        let compiler: [&[u8]; 2] = [b"magic", b"abi"];
        let base = key_of(&compiler, [0; 16], &Reads::default());

        for index in 0..compiler.len() {
            let mut changed = compiler;
            changed[index] = b"changed";

            assert_ne!(key_of(&changed, [0; 16], &Reads::default()), base, "part {index}");
        }
    }
}
