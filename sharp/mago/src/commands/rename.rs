//! `sharp rename <name> <new name>`: one command renames a declaration and every use of it.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::ColorChoice;
use clap::Parser;

use mago_allocator::LocalArena;
use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::object::TObject;
use mago_database::DatabaseReader;
use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_names::resolver::NamespaceClasses;
use mago_reporting::IssueCollection;
use mago_reporting::Level;
use mago_server::Server;
use mago_sharp_bridge::unit;
use mago_span::HasSpan;
use mago_syntax::cst::Argument;
use mago_syntax::cst::Node;
use mago_syntax::parser::parse_file_with_settings;
use mago_word::word;

use crate::commands::compile::WRITE_LOCK;
use crate::commands::compile::restored_server;
use crate::commands::compile::whole_workspace;
use crate::commands::r#move;
use crate::commands::show::Declaration;
use crate::commands::show::What;
use crate::commands::show::counted;
use crate::commands::show::dotted;
use crate::commands::show::family;
use crate::commands::show::listed;
use crate::commands::show::named;
use crate::commands::show::uses;
use crate::commands::show::words;
use crate::config::Configuration;
use crate::error::Error;
use crate::utils::write_by_rename;

/// Rename a method, property, constant or enum case, and every use of it.
#[derive(Parser, Debug)]
#[command(
    name = "rename",
    about = "Rename a declaration and every use of it.",
    long_about = "Rename a declaration and every use of it.\n\n\
                  The name is written as in `sharp show`. No file changes when the build would refuse the result, or \
                  when a line with an error may use the declaration."
)]
pub struct RenameCommand {
    /// The declaration's name, as `sharp show` takes it.
    pub name: String,

    /// The new name, without its class.
    pub new_name: String,
}

/// The places that take the new name in each file, by the offset of each in the file's contents.
type Places = BTreeMap<FileId, BTreeSet<u32>>;

/// Each file a rename changes, with its new contents.
type Files = Vec<(Arc<File>, Vec<u8>)>;

impl RenameCommand {
    /// Renames the declaration, in memory first, and writes the files only when the analysis accepts the result.
    ///
    /// # Errors
    ///
    /// Returns the error of loading or analyzing the project, or of writing a file.
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let workspace = &configuration.source.workspace;
        // The build's lock, so two edits, or an edit and a build, take turns.
        let _lock = mago_database::lock::exclusive(&workspace.join(unit::COMPILED_FOLDER).join(WRITE_LOCK))?;
        let orchestrator = whole_workspace(&configuration, color_choice, false)?;
        let mut server = restored_server(&configuration, &orchestrator, None)?;
        server.keep_restored_analysis();
        let before = server.analyze_changed()?.issues;

        let edit = match self.edit(&configuration, &server) {
            Ok(edit) => edit,
            Err(refusal) => return Ok(refused(&refusal)),
        };
        let mentions = self.mentions(&configuration, &server, &edit);
        let mut changed = Vec::new();
        for (file, contents) in &edit.files {
            server.database_mut().update(file.id, Cow::Owned(contents.clone()));
            changed.push(file.id);
        }
        let after = server.analyze_incremental(&changed)?.issues;
        if let Some(error) = new_error(&server, &before, &after) {
            return Ok(refused(&format!("{error}\nNo file changed.")));
        }
        if edit.renamed.as_ref().is_some_and(|(name, count)| found_uses(&server, name) != Some(*count)) {
            return Ok(refused(&format!(
                "error: `{}` would name another declaration in some places.\nNo file changed.",
                self.new_name
            )));
        }

        for (file, contents) in &edit.files {
            let Some(path) = &file.path else {
                continue;
            };
            match &edit.moved {
                Some((from, to)) if from == path => {
                    write_by_rename(to, contents)?;
                    std::fs::remove_file(from).map_err(|error| DatabaseError::io(IOAction::DeleteFile, from, error))?;
                }
                _ => write_by_rename(path, contents)?,
            }
        }
        println!("{}", edit.summary);
        for mention in mentions {
            println!("{mention}");
        }
        // The process ends here, so the analysis is left for the system to free.
        std::mem::forget(server);

        Ok(ExitCode::SUCCESS)
    }

    /// What the rename changes, or why it can't.
    fn edit(&self, configuration: &Configuration, server: &Server) -> Result<Edit, String> {
        let (name, parameter) = match self.name.strip_suffix(')').and_then(|name| name.split_once('(')) {
            Some((name, parameter)) => (name, Some(parameter)),
            None => (self.name.as_str(), None),
        };
        let mut found = named(server, name);
        if found.len() > 1 {
            let count = found.len();
            let names = listed(&found.into_iter().map(|declaration| declaration.name).collect::<Vec<_>>());

            return Err(format!("error: {count} declarations end in `{name}`: {names}."));
        }
        let declaration = found.pop().ok_or_else(|| format!("error: nothing is named `{name}`."))?;
        refuse_what_another_declares(server, &declaration)?;

        match parameter {
            Some(parameter) => self.parameter(configuration, server, &declaration, parameter),
            None => self.declaration(server, &declaration),
        }
    }

    /// The edit that renames `declaration` itself.
    fn declaration(&self, server: &Server, declaration: &Declaration) -> Result<Edit, String> {
        let (owner, short) = declaration.name.rsplit_once('.').unwrap_or(("", &declaration.name));
        self.refuse_a_taken_name(server, declaration, owner)?;

        let found = uses(server, declaration);
        let is_class = matches!(declaration.what, What::Class(_));
        let mut hidden = String::new();
        let mut left = Vec::new();
        for used in found.uses.iter().chain(&found.unknown).chain(&found.unparsed) {
            let parse_failed = server.parse_failed(used.file);
            let is_use = found.uses.iter().any(|other| std::ptr::eq(other, used));
            if is_use && !parse_failed {
                continue;
            }
            let file = file(server, used.file)?;
            let at = name_start(&file, used.at, short);
            let place = position(&file, file.contents_offset(at, false));
            if !parse_failed && !mago_database::markup::is_sharp_name(&file.name) {
                left.push(format!("{place}: this may use `{}`, and was left alone.", self.name));
                continue;
            }
            hidden.push_str(&may_use(&file, at, &place, &self.name, parse_failed));
        }
        if !hidden.is_empty() {
            return Err(format!("{hidden}Fix the error there first. No file changed."));
        }

        let mut places = Places::new();
        for used in &found.uses {
            let file = file(server, used.file)?;
            let at = name_start(&file, used.at, short);
            // An import may give the class another name, which stays.
            if !is_class
                || file.sharp_source().get(at as usize..).is_some_and(|rest| rest.starts_with(short.as_bytes()))
            {
                places.entry(used.file).or_default().insert(file.contents_offset(at, false));
            }
        }
        for (file_id, offset) in declared_at(server, declaration) {
            let file = file(server, file_id)?;
            let at = name_start(&file, offset, short);
            places.entry(file_id).or_default().insert(file.contents_offset(at, false));
        }

        let moved = if is_class { self.moved_file(server, declaration, short)? } else { None };
        let mut summary = summary(&declaration.name, &self.new_name, found.uses.iter().map(|used| used.file));
        if let Some(kept) = stored_name(server, declaration, owner, short) {
            summary = format!("{summary}\n{kept}");
        }
        for place in left {
            summary = format!("{summary}\n{place}");
        }
        let new_name = if owner.is_empty() { self.new_name.clone() } else { format!("{owner}.{}", self.new_name) };

        Ok(Edit {
            files: self.written(server, places, short)?,
            moved,
            summary,
            short: short.to_owned(),
            renamed: Some((new_name, found.uses.len())),
        })
    }

    /// The edit that renames the parameter `parameter` of the method `declaration`: where each method of its family
    /// declares and reads it, and where a call names it.
    fn parameter(
        &self,
        configuration: &Configuration,
        server: &Server,
        declaration: &Declaration,
        parameter: &str,
    ) -> Result<Edit, String> {
        let short = declaration.name.rsplit('.').next().unwrap_or_default();
        let mut places = Places::new();
        let mut used_in = Vec::new();
        for (file_id, offset) in declared_at(server, declaration) {
            let file = file(server, file_id)?;
            let at = name_start(&file, offset, short);
            let (declared, reads) = parameter_places(configuration, &file, at, parameter.as_bytes())
                .ok_or_else(|| format!("error: `{}` has no parameter `{parameter}`.", declaration.name))?;
            let offsets = places.entry(file_id).or_default();
            offsets.insert(file.contents_offset(declared, false));
            for read in reads {
                offsets.insert(file.contents_offset(read, false));
                used_in.push(file_id);
            }
        }

        let found = uses(server, declaration);
        let mut hidden = String::new();
        for (used, is_use) in
            found.uses.iter().map(|used| (used, true)).chain(found.unknown.iter().map(|used| (used, false)))
        {
            let file = file(server, used.file)?;
            let at = name_start(&file, used.at, short);
            let Some(named) = named_argument(configuration, &file, at + short.len() as u32, parameter.as_bytes())
            else {
                continue;
            };
            let parse_failed = server.parse_failed(used.file);
            if !is_use || parse_failed {
                let place = position(&file, file.contents_offset(at, false));
                hidden.push_str(&may_use(&file, at, &place, &declaration.name, parse_failed));
                continue;
            }
            places.entry(used.file).or_default().insert(file.contents_offset(named, false));
            used_in.push(used.file);
        }
        if !hidden.is_empty() {
            return Err(format!("{hidden}Fix the error there first. No file changed."));
        }

        let summary = summary(&format!("{}({parameter})", declaration.name), &self.new_name, used_in.into_iter());

        Ok(Edit {
            files: self.written(server, places, parameter)?,
            moved: None,
            summary,
            short: parameter.to_owned(),
            renamed: None,
        })
    }

    /// Refuses a new name the class or namespace of `declaration` already declares, or a class above or below it.
    fn refuse_a_taken_name(&self, server: &Server, declaration: &Declaration, owner: &str) -> Result<(), String> {
        let mut owners = vec![owner.to_owned()];
        if let What::Member { .. } | What::Callee(FunctionLikeIdentifier::Method(..)) = declaration.what {
            let codebase = server.codebase();
            let mut related = family(server, declaration.what).into_iter().collect::<Vec<_>>();
            for class in related.clone() {
                if let Some(metadata) = codebase.class_likes.get(&class) {
                    related.extend(metadata.all_parent_classes.iter().chain(&metadata.all_parent_interfaces));
                }
            }
            owners.extend(
                related
                    .iter()
                    .filter_map(|class| Some(dotted(codebase.class_likes.get(class)?.original_name.as_bytes()))),
            );
        }
        for owner in owners {
            let sibling = if owner.is_empty() { self.new_name.clone() } else { format!("{owner}.{}", self.new_name) };
            let Some(taken) = named(server, &sibling).into_iter().find(|taken| taken.name == sibling) else {
                continue;
            };
            let file = file(server, taken.line_of.file_id)?;
            let at = name_start(&file, taken.line_of.start.offset, &self.new_name);
            let place = position(&file, file.contents_offset(at, false));
            let holder = owner.rsplit('.').next().unwrap_or_default();

            return Err(format!("{place}: error: `{holder}` already declares `{}`.\nNo file changed.", self.new_name));
        }

        Ok(())
    }

    /// The path the file of the class `declaration` has and takes, when the file is named after the class.
    fn moved_file(
        &self,
        server: &Server,
        declaration: &Declaration,
        short: &str,
    ) -> Result<Option<(PathBuf, PathBuf)>, String> {
        let file = file(server, declaration.line_of.file_id)?;
        let Some(from) = file.path.clone().filter(|path| path.file_stem().is_some_and(|stem| stem == short)) else {
            return Ok(None);
        };
        let extension = from.extension().and_then(|extension| extension.to_str()).unwrap_or_default();
        let to = from.with_file_name(format!("{}.{extension}", self.new_name));
        if to.exists() {
            return Err(format!("error: `{}` is already there.\nNo file changed.", to.display()));
        }

        Ok(Some((from, to)))
    }

    /// The contents of each file of `places` with the new name at each place.
    fn written(&self, server: &Server, places: Places, short: &str) -> Result<Files, String> {
        let mut files = Vec::new();
        for (file_id, offsets) in places {
            let file = file(server, file_id)?;
            let mut contents = file.contents().to_vec();
            // Last first, so each offset still says where its name stands.
            for offset in offsets.into_iter().rev() {
                let start = offset as usize;
                if contents.get(start..start + short.len()) != Some(short.as_bytes()) {
                    let place = position(&file, offset);

                    return Err(format!("{place}: error: `{short}` is not written here.\nNo file changed."));
                }
                contents.splice(start..start + short.len(), self.new_name.bytes());
            }
            files.push((file, contents));
        }

        Ok(files)
    }

    /// Each string of the project that writes the old name, which a rename leaves alone, since a string may mean
    /// anything, with its place after the rename.
    fn mentions(&self, configuration: &Configuration, server: &Server, edit: &Edit) -> Vec<String> {
        let short = edit.short.as_str();
        let mut files = server.database().files().filter(|file| file.file_type == FileType::Host).collect::<Vec<_>>();
        files.sort_by(|a, b| a.name.cmp(&b.name));
        let mut mentions = Vec::new();
        for file in files {
            if words(file.contents(), short.as_bytes()).next().is_none() {
                continue;
            }
            let contents = edit.files.iter().find(|(changed, _)| changed.id == file.id);
            let contents = contents.map_or_else(|| file.contents().to_vec(), |(_, contents)| contents.clone());
            let renamed = Arc::new(File::ephemeral(Cow::Owned(file.name.to_vec()), Cow::Owned(contents)));
            for string in r#move::read(configuration, Arc::clone(&renamed), &NamespaceClasses::default()).strings {
                let start = renamed.contents_offset(string.start.offset, false);
                let end = renamed.contents_offset(string.end.offset, true);
                let text = renamed.contents().get(start as usize..end as usize).unwrap_or_default();
                for offset in words(text, short.as_bytes()) {
                    mentions.push(format!(
                        "{}: a string names `{short}`, which is now `{}`. Check it by hand.",
                        position(&renamed, start + offset),
                        self.new_name
                    ));
                }
            }
        }

        mentions
    }
}

/// Each file a rename changes, the file it renames, and what it says of itself.
struct Edit {
    files: Files,
    /// The path a renamed class's file has and takes.
    moved: Option<(PathBuf, PathBuf)>,
    summary: String,
    /// The name the edit replaces.
    short: String,
    /// The full name the declaration takes and how many uses it has, so the edit can see that each still names it.
    renamed: Option<(String, usize)>,
}

/// How many uses the declaration `name` has, or none when nothing is named so.
fn found_uses(server: &Server, name: &str) -> Option<usize> {
    let declaration = named(server, name).into_iter().find(|declaration| declaration.name == name)?;

    Some(uses(server, &declaration).uses.len())
}

/// What a rename says it did.
fn summary(old: &str, new: &str, used_in: impl Iterator<Item = FileId>) -> String {
    let used_in = used_in.collect::<Vec<_>>();
    let uses = counted(used_in.len(), "use", "uses");
    let files = counted(used_in.into_iter().collect::<BTreeSet<_>>().len(), "file", "files");

    format!("Renamed {old} to {new}: {uses} in {files}.")
}

/// The line that says the place at `at` of `file` may use `name`.
fn may_use(file: &File, at: u32, place: &str, name: &str, parse_failed: bool) -> String {
    let receiver = receiver(file.sharp_source(), at as usize);
    let why = if parse_failed {
        "its file doesn't parse".to_owned()
    } else if receiver.is_empty() {
        "the type it is called on is unknown".to_owned()
    } else {
        format!("the type of `{receiver}` is unknown")
    };

    format!("{place}: error: This may use `{name}`: {why}.\n")
}

/// Where the method whose name starts at `at` of `file` declares the parameter `parameter`, and where it reads and
/// writes it.
fn parameter_places(configuration: &Configuration, file: &File, at: u32, parameter: &[u8]) -> Option<(u32, Vec<u32>)> {
    let arena = LocalArena::new();
    let program = parse_file_with_settings(&arena, file, configuration.parser.to_settings());
    let mut nodes = vec![Node::Program(program)];
    while let Some(node) = nodes.pop() {
        if let Node::Method(method) = node
            && method.name.span.start.offset == at
        {
            let declared = method
                .parameter_list
                .parameters
                .iter()
                .find(|declared| declared.variable.name == parameter)?
                .variable
                .span
                .start
                .offset;
            let mut reads = Vec::new();
            let mut body = vec![node];
            while let Some(node) = body.pop() {
                if let Node::ConstantAccess(access) = node
                    && access.name.value() == parameter
                {
                    reads.push(access.name.span().start.offset);
                }
                body.extend(node.children());
            }

            return Some((declared, reads));
        }
        nodes.extend(node.children());
    }

    None
}

/// Where the arguments of the call whose method name ends at `after` name the parameter `parameter`.
fn named_argument(configuration: &Configuration, file: &File, after: u32, parameter: &[u8]) -> Option<u32> {
    let source = file.sharp_source();
    let open = after + u32::try_from(source.get(after as usize..)?.iter().position(|byte| *byte == b'(')?).ok()?;
    let arena = LocalArena::new();
    let program = parse_file_with_settings(&arena, file, configuration.parser.to_settings());
    let mut nodes = vec![Node::Program(program)];
    while let Some(node) = nodes.pop() {
        if let Node::ArgumentList(list) = node
            && list.left_parenthesis.start.offset == open
        {
            return list.arguments.iter().find_map(|argument| match argument {
                Argument::Named(named) if named.name.value == parameter => Some(named.name.span.start.offset),
                _ => None,
            });
        }
        nodes.extend(node.children());
    }

    None
}

/// Refuses a declaration the project doesn't write, and a method another type asks for, whose name is renamed.
fn refuse_what_another_declares(server: &Server, declaration: &Declaration) -> Result<(), String> {
    let name = &declaration.name;
    if file(server, declaration.line_of.file_id)?.file_type != FileType::Host {
        return Err(format!("error: `{name}` is not declared by this project.\nNo file changed."));
    }
    let What::Callee(FunctionLikeIdentifier::Method(class, method)) = declaration.what else {
        return Ok(());
    };
    let codebase = server.codebase();
    let Some(metadata) = codebase.class_likes.get(&class) else {
        return Ok(());
    };
    let asking = metadata
        .all_parent_interfaces
        .iter()
        .chain(&metadata.all_parent_classes)
        .filter_map(|parent| codebase.class_likes.get(parent).map(|metadata| (*parent, metadata)))
        .find(|(parent, _)| {
            codebase.function_likes.get(&(*parent, method)).is_some_and(|metadata| metadata.name_span.is_some())
        });
    let Some((_, parent)) = asking else {
        return Ok(());
    };
    let parent = String::from_utf8_lossy(parent.original_name.as_bytes()).replace('\\', ".");
    let short = name.rsplit('.').next().unwrap_or_default();

    Err(format!(
        "error: `{name}` is `{parent}.{short}`. Rename that one, which renames every implementation.\n\
         No file changed."
    ))
}

/// What keeps the data a renamed property is stored under: a struct's field names a key of its JSON, and a table's
/// property names its column.
fn stored_name(server: &Server, declaration: &Declaration, owner: &str, short: &str) -> Option<String> {
    let What::Member { class, member } = declaration.what else {
        return None;
    };
    let codebase = server.codebase();
    let metadata = codebase.class_likes.get(&class)?;
    let property = metadata.properties.get(&member)?;
    let owner = owner.rsplit('.').next().unwrap_or_default();
    if metadata.flags.is_struct() && !property.has_attribute(codebase, word("Sharp\\Key")) {
        return Some(format!("`{short}` is also a key of the JSON of `{owner}`. Add `[Key(\"{short}\")]` to keep it."));
    }
    let set = word("Sharp\\Data\\DbSet");
    let is_entity = codebase.class_likes.values().flat_map(|context| context.properties.values()).any(|table| {
        table.type_metadata.as_ref().is_some_and(|declared| {
            declared.type_union.types.iter().any(|atomic| {
                matches!(atomic, TAtomic::Object(TObject::Named(named))
                if codebase.class_key(named.name) == codebase.class_key(set)
                    && named.get_type_parameters().into_iter().flatten().flat_map(|entity| entity.types.iter()).any(
                        |entity| matches!(entity, TAtomic::Object(TObject::Named(entity))
                            if codebase.class_key(entity.name) == class),
                    ))
            })
        })
    });

    (is_entity && !property.has_attribute(codebase, word("Sharp\\Data\\Column")))
        .then(|| format!("`{short}` is also a column of `{owner}`. Add `[Column(\"{short}\")]` to keep it."))
}

/// Prints why no file changed.
fn refused(why: &str) -> ExitCode {
    eprintln!("{why}");

    ExitCode::FAILURE
}

fn file(server: &Server, file_id: FileId) -> Result<Arc<File>, String> {
    server.database().get(&file_id).map_err(|error| format!("error: {error}"))
}

/// `path:line:column` of `offset` of `file`'s contents.
fn position(file: &File, offset: u32) -> String {
    let line = file.line_number(offset);
    let column = offset - file.lines().get(line as usize).copied().unwrap_or_default();

    format!("{}:{}:{}", String::from_utf8_lossy(&file.name), line + 1, column + 1)
}

/// Where the name `short` starts in the PHP# of `file`, given the offset of its first byte, its last byte, or of what
/// declares it.
fn name_start(file: &File, offset: u32, short: &str) -> u32 {
    let source = file.sharp_source();
    let at = offset as usize;
    let found = if source.get(at..).is_some_and(|rest| rest.starts_with(short.as_bytes())) {
        at
    } else if source.get(..=at).is_some_and(|head| head.ends_with(short.as_bytes())) {
        at + 1 - short.len()
    } else {
        source
            .get(at..)
            .and_then(|rest| rest.windows(short.len()).position(|window| window == short.as_bytes()))
            .map_or(at, |ahead| at + ahead)
    };

    u32::try_from(found).unwrap_or(offset)
}

/// The name written before the `.` or `?.` in front of `at`, as `order`, or nothing.
fn receiver(source: &[u8], at: usize) -> String {
    let head = source.get(..at).unwrap_or_default().trim_ascii_end();
    let Some(head) = head.strip_suffix(b".") else {
        return String::new();
    };
    let head = head.strip_suffix(b"?").unwrap_or(head).trim_ascii_end();
    let start = head
        .iter()
        .rposition(|byte| !(byte.is_ascii_alphanumeric() || *byte == b'_' || *byte == b'.'))
        .map_or(0, |before| before + 1);

    String::from_utf8_lossy(&head[start..]).into_owned()
}

/// Where the declaration is written, and where each method that overrides it is.
fn declared_at(server: &Server, declaration: &Declaration) -> Vec<(FileId, u32)> {
    let mut at = vec![(declaration.line_of.file_id, declaration.line_of.start.offset)];
    if let What::Callee(FunctionLikeIdentifier::Method(_, method)) = declaration.what {
        for class in family(server, declaration.what) {
            if let Some(name) =
                server.codebase().function_likes.get(&(class, method)).and_then(|metadata| metadata.name_span)
            {
                at.push((name.file_id, name.start.offset));
            }
        }
    }

    at
}

/// The first error `after` holds that `before` doesn't, by the file and the code of each, as a line that names its
/// place.
fn new_error(server: &Server, before: &IssueCollection, after: &IssueCollection) -> Option<String> {
    let errors = |issues: &IssueCollection| {
        let mut counts = BTreeMap::new();
        for issue in issues.iter().filter(|issue| issue.level == Level::Error) {
            let file = issue.annotations.first().map(|annotation| annotation.span.file_id);
            *counts.entry((file, issue.code.clone())).or_insert(0_usize) += 1;
        }

        counts
    };
    let held = errors(before);
    let (key, _) =
        errors(after).into_iter().find(|(key, count)| held.get(key).copied().unwrap_or_default() < *count)?;
    let issue = after.iter().filter(|issue| issue.level == Level::Error).find(|issue| {
        issue.code == key.1 && issue.annotations.first().map(|annotation| annotation.span.file_id) == key.0
    })?;
    let place = issue.annotations.first().and_then(|annotation| {
        let file = file(server, annotation.span.file_id).ok()?;

        Some(format!("{}: ", position(&file, file.contents_offset(annotation.span.start.offset, false))))
    });

    Some(format!("{}error: {}", place.unwrap_or_default(), issue.message))
}
