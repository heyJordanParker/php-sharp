//! Compiles again only the files of the app that an edit changed, from what the last whole compile of the program kept.
//! Where the edit changed more than the code inside those files, nothing is kept of it, and the whole program compiles.

use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use mago_codex::metadata::CodebaseMetadata;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_names::resolver::NamespaceClasses;
use mago_native::front;
use mago_native::front::HeldEffects;
use mago_native::link::Library;
use mago_native::link::Ready;
use mago_native::llvm::Held;
use mago_native::llvm::Object;
use mago_native::mir::Program;
use mago_native::order::Owner;
use mago_native::parts::Parts;
use mago_native::record::Declares;
use mago_native::record::Edits;
use mago_native::record::Inputs;
use mago_native::record::Record;
use mago_native::record::Source;
use mago_orchestrator::service::phase::Phase;
use mago_server::Server;
use mago_sharp_bridge::CheckedProgram;
use mago_sharp_bridge::unit;

use super::Answer;
use super::Declaring;
use super::Lowering;
use super::Named;
use super::NamedByApp;
use super::Question;
use crate::config::Configuration;

/// How many files an edit changes at the most for them to compile alone. A whole compile of more takes about as long.
const MOST: usize = 32;

/// Whether the file is one of the app's own, whose text alone an edit changes.
pub(super) fn is_source(file: &File) -> bool {
    file.name.starts_with(b"app/") && file.name.ends_with(b".sharp")
}

/// The files of the record and of the edits since, beside `record`, which says what the executable was compiled from.
fn paths(record: &Path) -> (PathBuf, PathBuf) {
    (record.with_extension("record"), record.with_extension("edits"))
}

/// A bit for each library that one of `files` names a function of.
fn libraries<'file>(files: impl Iterator<Item = &'file File>) -> u8 {
    let mut named = 0;
    for file in files {
        for (bit, library) in Library::ALL.into_iter().enumerate() {
            if cfg!(target_os = "linux") && super::file_names_one_of(file, library.functions()) {
                named |= 1 << bit;
            }
        }
    }

    named
}

/// What the program of `server` is compiled from, with `others` the hash of all but the app's own text. None when a
/// file of the app is no longer there.
pub(super) fn inputs(server: &Server, others: [u8; 16], named: NamedByApp) -> Option<Inputs> {
    let files: Vec<Arc<File>> = server.database().files().filter(|file| is_source(file)).collect();
    let declarations = server.declarations_hashes(&files);
    let others_files: Vec<Arc<File>> = server.database().files().filter(|file| !is_source(file)).collect();
    let sources = files
        .iter()
        .zip(declarations)
        .map(|(file, declarations)| {
            let named = named.files.iter().find(|(id, _)| *id == file.id)?.1;
            let (name, hash) = (file.name.to_vec(), file.source_hash());

            Some(Source { name, hash, declarations, named, libraries: libraries(std::iter::once(&**file)) })
        })
        .collect::<Option<_>>()?;

    Some(Inputs {
        others,
        sources,
        classes: named.classes,
        libraries: libraries(others_files.iter().map(|file| &**file)),
    })
}

/// Keeps what the next compile starts from. Without it that one compiles the whole program, and nothing else is lost.
pub(super) fn write(
    path: &Path,
    inputs: Inputs,
    program: &Program,
    lowered: Lowering,
    owners: &[Owner],
    parts: &Parts,
) {
    let Lowering { tables, files, used } = lowered;
    let record = Record::new(inputs, program, &tables, files, used, owners, parts.clone());
    let (path, edits) = paths(path);
    let _ = std::fs::remove_file(edits);
    if let (Some(bytes), Some(folder)) = (record.write(), path.parent()) {
        let _ = std::fs::create_dir_all(folder);
        let _ = std::fs::write(path, bytes);
    }
}

/// What the last compile left, read before anything says what changed since, as none of it follows from that.
#[derive(Debug)]
pub(super) struct Prepared {
    record: Record,
    edits: Edits,
    edits_path: PathBuf,
    effects: HeldEffects,
    tables: front::Tables,
    held: Held,
    ready: Option<Ready>,
}

/// The libraries a program that is compiled from `inputs` links.
fn linked(inputs: &Inputs) -> Vec<Library> {
    let named = inputs.sources.iter().fold(inputs.libraries, |named, source| named | source.libraries);
    let libraries = Library::ALL.into_iter().enumerate().filter(|(bit, _)| named & (1 << bit) != 0);

    libraries.map(|(_, library)| library).collect()
}

/// Reads what the last compile left beside `record` and in `objects`, of the program that starts in the file `entry`.
/// `ready` gives what a link with the libraries it linked starts from.
///
/// # Errors
///
/// Returns why the whole program has to compile.
pub(super) fn prepare(
    record: &Path,
    objects: &Path,
    entry: Option<&str>,
    ready: impl FnOnce(&[Library]) -> Option<Ready> + Send,
) -> Result<Prepared, String> {
    let (record_path, edits_path) = paths(record);
    let bytes = std::fs::read(record_path).map_err(|_| "no compile left a record")?;
    let mut record = Record::read(&bytes).ok_or("the record can't be read")?;
    let hash = unit::source_hash(&bytes);
    let edits = std::fs::read(&edits_path).ok().and_then(|bytes| Edits::read(&bytes));
    let mut edits = edits.filter(|edits| edits.record == hash).unwrap_or_default();
    edits.record = hash;
    for (place, source) in &edits.sources {
        *record.inputs.sources.get_mut(*place).ok_or("the edits are of another record")? = source.clone();
    }
    for (place, key) in &edits.parts {
        record.rekey(*place, *key).ok_or("the edits are of another record")?;
    }
    let declared = || {
        let (declared, bound) = record.declares().ok_or("the record can't be read")?;
        let effects = HeldEffects::of(&declared);
        let plain = mago_hash::HashMap::default();
        let tables = front::Tables::new(declared, record.used(), entry, None, &bound, false, plain)?;

        Ok::<_, String>((effects, tables))
    };
    let held = || rayon::join(mago_native::llvm::warm_up, || Held::read(record.parts(), objects)).1;
    let linked = linked(&record.inputs);
    let (declared, (held, ready)) = rayon::join(declared, || rayon::join(held, || ready(&linked)));
    let (effects, tables) = declared?;

    Ok(Prepared { record, edits, edits_path, effects, tables, held, ready })
}

/// What a link of the program takes: its objects, its libraries, and what was ready of the link, when anything was.
type Compiled = (Vec<Object>, Vec<Library>, Option<Ready>);

/// Compiles the files an edit changed since `prepared`, and gives the objects of the whole program, which are kept in
/// `objects`, the libraries it links, and what the link starts from when `prepared` has it. `others` is the hash of all the program is compiled from but the app's own
/// text.
///
/// # Errors
///
/// Returns why the whole program has to compile.
pub(super) fn compile(
    server: &Server,
    configuration: &Configuration,
    others: [u8; 16],
    prepared: Prepared,
    objects: &Path,
) -> Result<Compiled, String> {
    let Prepared { mut record, mut edits, edits_path, effects: held_effects, tables, held, ready } = prepared;
    if record.inputs.others != others {
        return Err("more than the app's own code changed".to_owned());
    }
    let files: Vec<Arc<File>> = server.database().files().filter(|file| is_source(file)).collect();
    let mut changed: Vec<(usize, Arc<File>)> = Vec::new();
    for file in &files {
        let place = record.inputs.sources.iter().position(|source| source.name == *file.name);
        let place = place.ok_or("a file is new")?;
        if record.inputs.sources[place].hash != file.source_hash() {
            changed.push((place, Arc::clone(file)));
        }
    }
    if changed.len() > MOST {
        return Err(format!("{} files changed", changed.len()));
    }
    let app = NamespaceClasses::new(record.inputs.classes.iter().map(|name| (name, true)));
    let of_changed: Vec<Arc<File>> = changed.iter().map(|(_, file)| Arc::clone(file)).collect();
    for ((place, file), declarations) in changed.iter().zip(server.declarations_hashes(&of_changed)) {
        let held = &mut record.inputs.sources[*place];
        let named = Named::of(file, &app).hash();
        let name = String::from_utf8_lossy(&file.name);
        if declarations.is_none() || declarations != held.declarations {
            return Err(format!("{name} declares something else"));
        }
        if named != held.named {
            return Err(format!("{name} names something else"));
        }
        held.hash = file.source_hash();
        held.libraries = libraries(std::iter::once(&**file));
        edits.sources.insert(*place, held.clone());
    }

    let lowering = Phase::start("native again");
    let ids: BTreeSet<FileId> = changed.iter().map(|(_, file)| file.id).collect();
    let effects = server.effects();
    let answer = |question: &Question, checked: &CheckedProgram<'_>, codebase: &CodebaseMetadata| {
        Ok::<_, front::Unsupported>(match question {
            Question::Declares => {
                let declared = front::declare(checked, codebase, false, effects)?;
                let bound = front::bindings(checked, codebase, false)?;
                let kept = Declares::of(&declared, &bound);

                Answer::Declares(Declaring { file: checked.file().name.to_vec(), declared, bound, kept })
            }
            Question::Lowers(tables) => Answer::Lowers(front::lower(checked, codebase, tables)?),
        })
    };
    let (program, parts) = server
        .with_checked_programs(
            |file| ids.contains(&file.id),
            configuration.stack_size,
            answer,
            |ask| {
                let refused = "a file does not compile".to_owned();
                let mut places = Vec::new();
                for answered in ask(Question::Declares).map_err(|error| error.to_string())? {
                    let Ok(Ok(Answer::Declares(file))) = answered else { return Err(refused) };
                    let place = file.kept.and_then(|kept| record.place(&file.file, &kept));
                    places.push(place.ok_or("a file declares something else")?);
                }
                if !held_effects.still_hold(server.codebase(), effects) {
                    return Err("a method has other effects".to_owned());
                }
                let tables = Arc::new(tables);
                let mut lowered = Vec::new();
                for (answered, place) in ask(Question::Lowers(Arc::clone(&tables)))
                    .map_err(|error| error.to_string())?
                    .into_iter()
                    .zip(places)
                {
                    let Ok(Ok(Answer::Lowers(file))) = answered else { return Err(refused) };
                    lowered.push((place, file));
                }

                record.again(&tables, lowered).map_err(str::to_owned)
            },
        )
        .map_err(|error| error.to_string())??;
    lowering.end();

    let object = Phase::start("native object");
    if !held.holds(record.parts(), &parts) {
        return Err("an object is gone".to_owned());
    }
    let written = mago_native::llvm::write_parts(&program, None, record.parts(), false, (objects, held))?;
    object.end();
    edits.parts.extend(parts.iter().map(|part| (*part, record.key(*part))));
    let edits = edits.write().ok_or("the edits can't be written")?;
    std::fs::write(edits_path, edits).map_err(|error| error.to_string())?;

    Ok((written, linked(&record.inputs), ready))
}
