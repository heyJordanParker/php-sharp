//! The namespaces of a project, and the classes of one, as `sharp graph` prints them.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write as _;

use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_server::Server;

use crate::commands::graph::is_own;
use crate::commands::graph::is_test;
use crate::commands::graph::line;
use crate::commands::graph::names;
use crate::commands::show::Declaration;
use crate::commands::show::What;
use crate::commands::show::dotted;
use crate::commands::show::file_of;
use crate::commands::show::line_of;
use crate::commands::show::member_list;
use crate::commands::show::signature;
use crate::commands::trace::on_one_line;
use crate::error::Error;

/// What the files of a namespace hold and name.
#[derive(Default)]
struct Namespace {
    folders: BTreeSet<String>,
    classes: BTreeSet<String>,
    /// The other namespaces whose classes they name, PHP's own classes left out, which stand in none.
    used: BTreeSet<String>,
}

/// Each namespace of the project outside its tests, with its folder, the namespaces of the project it uses, and its
/// classes.
pub(crate) fn project(server: &Server) -> Result<String, Error> {
    let namespaces = read(server)?;

    let mut shown = String::new();
    for (name, held) in &namespaces {
        let folders = Vec::from_iter(held.folders.iter().map(String::as_str)).join(", ");
        let used = Vec::from_iter(held.used.iter().filter(|used| namespaces.contains_key(*used)).map(String::as_str));
        let used = if used.is_empty() { String::new() } else { format!(" -> {}", used.join(", ")) };
        let classes = Vec::from_iter(held.classes.iter().map(String::as_str)).join(", ");
        let _ = writeln!(shown, "{name} {folders}{used}\n {classes}");
    }

    Ok(shown)
}

/// The namespaces that use the namespace `name`, the ones it uses, and the signature of each class and function it
/// `held`, with those of the members a class shows other code.
pub(crate) fn namespace(server: &Server, name: &str, held: &[Declaration]) -> Result<String, Error> {
    let namespaces = read(server)?;
    let callers = namespaces.iter().filter(|(_, other)| other.used.contains(name)).map(|(other, _)| other);
    let used = namespaces.get(name).into_iter().flat_map(|own| own.used.iter().cloned());

    let mut shown = format!("# Graph: {name}\n");
    shown.push_str(&line("Incoming", callers.map(|other| format!("<- {other}")), ", "));
    shown.push_str(&line("Downstream", used, ", "));
    let mut last = String::new();
    for declaration in held {
        let file = file_of(server, declaration.span)?;
        let path = String::from_utf8_lossy(&file.name).into_owned();
        if path != last {
            let _ = writeln!(shown, "\n=== {path}");
            last = path;
        }
        let source = String::from_utf8_lossy(file.sharp_source());
        let written = &source[declaration.span.start.offset as usize..declaration.span.end.offset as usize];
        let head = on_one_line(&signature(written));
        let _ = writeln!(shown, "{head}");
        if !matches!(declaration.what, What::Class(_)) {
            continue;
        }
        let mut until = 0;
        for (member, signature) in member_list(server, declaration)? {
            // The line of a constructor or of an event holds the properties it declares.
            if member.span.start.offset < until || head.contains(&signature) || is_private(&signature) {
                continue;
            }
            until = member.span.end.offset;
            let signature = on_one_line(&signature);
            let _ = writeln!(shown, "{} {signature}", line_of(&file, member.line_of.start.offset) + 1);
        }
    }

    Ok(shown)
}

/// Whether the modifiers before a member's type and name say `private`.
fn is_private(signature: &str) -> bool {
    signature.split_whitespace().take_while(|word| !word.contains('(')).any(|word| word == "private")
}

/// Each namespace with a class of the project, the tests left out.
fn read(server: &Server) -> Result<BTreeMap<String, Namespace>, Error> {
    let codebase = server.codebase();
    let split = |class: &ClassLikeMetadata| {
        let name = dotted(class.original_name.as_bytes());

        match name.rsplit_once('.') {
            Some((namespace, short)) => (namespace.to_owned(), short.to_owned()),
            None => (String::new(), name),
        }
    };

    let mut namespaces: BTreeMap<String, Namespace> = BTreeMap::new();
    let mut files = BTreeMap::new();
    for class in codebase.class_likes.values().filter(|class| class.name_span.is_some() && is_own(server, class)) {
        let path = String::from_utf8_lossy(&file_of(server, class.span)?.name).into_owned();
        if is_test(&path) {
            continue;
        }
        let (name, short) = split(class);
        let held = namespaces.entry(name.clone()).or_default();
        held.folders.insert(path.rsplit_once('/').map_or(".", |(folder, _)| folder).to_owned());
        held.classes.insert(short);
        files.insert(path, (class.span.file_id, name));
    }
    for (file, name) in files.into_values() {
        let used: Vec<String> = names(server, file)
            .into_iter()
            .filter_map(|used| codebase.get_class_like(used))
            .map(|used| split(used).0)
            .filter(|used| *used != name && !used.is_empty())
            .collect();
        namespaces.entry(name).or_default().used.extend(used);
    }

    Ok(namespaces)
}
