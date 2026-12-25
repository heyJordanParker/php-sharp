//! `sharp rename <name> <new name>`: one command renames a declaration and every use of it.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::process::ExitCode;
use std::sync::Arc;

use clap::ColorChoice;
use clap::Parser;

use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_reporting::IssueCollection;
use mago_reporting::Level;
use mago_server::Server;

use crate::commands::compile::restored_server;
use crate::commands::compile::whole_workspace;
use crate::commands::show::Declaration;
use crate::commands::show::Use;
use crate::commands::show::What;
use crate::commands::show::counted;
use crate::commands::show::family;
use crate::commands::show::listed;
use crate::commands::show::named;
use crate::commands::show::uses;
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
        let orchestrator = whole_workspace(&configuration, color_choice, false)?;
        let mut server = restored_server(&configuration, &orchestrator, None)?;
        server.keep_restored_analysis();
        let before = server.analyze_changed()?.issues;

        let (files, summary) = match self.edited(&server) {
            Ok(edited) => edited,
            Err(refusal) => return Ok(refused(&refusal)),
        };
        let mut changed = Vec::new();
        for (file, contents) in &files {
            server.database_mut().update(file.id, Cow::Owned(contents.clone()));
            changed.push(file.id);
        }
        let after = server.analyze_incremental(&changed)?.issues;
        if let Some(error) = new_error(&server, &before, &after) {
            return Ok(refused(&format!("{error}\nNo file changed.")));
        }

        for (file, contents) in &files {
            if let Some(path) = &file.path {
                write_by_rename(path, contents)?;
            }
        }
        println!("{summary}");
        // The process ends here, so the analysis is left for the system to free.
        std::mem::forget(server);

        Ok(ExitCode::SUCCESS)
    }

    /// Each file the rename changes, and the line that says what it did, or why it can't.
    fn edited(&self, server: &Server) -> Result<(Files, String), String> {
        let mut found = named(server, &self.name);
        if found.len() > 1 {
            let count = found.len();
            let names = listed(&found.into_iter().map(|declaration| declaration.name).collect::<Vec<_>>());

            return Err(format!("error: {count} declarations end in `{}`: {names}.", self.name));
        }
        let declaration = found.pop().ok_or_else(|| format!("error: nothing is named `{}`.", self.name))?;
        if matches!(declaration.what, What::Class(_) | What::Callee(FunctionLikeIdentifier::Function(_))) {
            return Err(format!("error: `{}` is not a member of a class. No file changed.", declaration.name));
        }
        refuse_what_another_declares(server, &declaration)?;
        let (owner, short) = declaration.name.rsplit_once('.').unwrap_or(("", &declaration.name));
        self.refuse_a_taken_name(server, owner)?;

        let found = uses(server, &declaration);
        let mut hidden = String::new();
        for used in found.unknown.iter().chain(&found.unparsed) {
            let file = file(server, used.file)?;
            let at = name_start(&file, used.at, short);
            let receiver = receiver(file.sharp_source(), at as usize);
            let why = if receiver.is_empty() || server.parse_failed(used.file) {
                "its file doesn't parse".to_owned()
            } else {
                format!("the type of `{receiver}` is unknown")
            };
            let place = position(&file, file.contents_offset(at, false));
            hidden.push_str(&format!("{place}: error: This may use `{}`: {why}.\n", self.name));
        }
        if !hidden.is_empty() {
            return Err(format!("{hidden}Fix the error there first. No file changed."));
        }

        let mut places = Places::new();
        for used in &found.uses {
            place(server, &mut places, used, short)?;
        }
        for (file_id, offset) in declared_at(server, &declaration) {
            let file = file(server, file_id)?;
            let at = name_start(&file, offset, short);
            places.entry(file_id).or_default().insert(file.contents_offset(at, false));
        }

        let used_in = found.uses.iter().map(|used| used.file).collect::<BTreeSet<_>>().len();
        let uses = counted(found.uses.len(), "use", "uses");
        let files = counted(used_in, "file", "files");
        let summary = format!("Renamed {} to {}: {uses} in {files}.", declaration.name, self.new_name);

        Ok((self.written(server, places, short)?, summary))
    }

    /// Refuses a new name the class `owner` already declares.
    fn refuse_a_taken_name(&self, server: &Server, owner: &str) -> Result<(), String> {
        let sibling = format!("{owner}.{}", self.new_name);
        let Some(taken) = named(server, &sibling).into_iter().find(|taken| taken.name == sibling) else {
            return Ok(());
        };

        let file = file(server, taken.line_of.file_id)?;
        let place = position(&file, file.contents_offset(taken.line_of.start.offset, false));
        let class = owner.rsplit('.').next().unwrap_or_default();

        Err(format!("{place}: error: `{class}` already declares `{}`.\nNo file changed.", self.new_name))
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

/// Adds the name a use writes to the places that take the new name.
fn place(server: &Server, places: &mut Places, used: &Use, short: &str) -> Result<(), String> {
    let file = file(server, used.file)?;
    let at = name_start(&file, used.at, short);
    places.entry(used.file).or_default().insert(file.contents_offset(at, false));

    Ok(())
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
