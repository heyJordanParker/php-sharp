//! The part of an app that runs in the browser: its pages that say so, and every class they use.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use mago_database::DatabaseReader;
use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_database::file::FolderNamespace;
use mago_database::markup::Drawn;
use mago_database::markup::first_event;
use mago_database::markup::is_markup_name;
use mago_database::markup::lower_page;
use mago_hash::HashMap;
use mago_native::front;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_server::Server;
use mago_span::Position;
use mago_span::Span;

use crate::commands::native::declared_classes;
use crate::commands::native::is_compiled;
use crate::error::Error;

mod routes;

/// The first line of a page that runs in the browser.
pub(crate) const RENDER_MODE: &[u8] = b"@rendermode InteractiveWebAssembly";

/// The file of the class whose `main` starts the program of the pages.
const PROGRAM: &str = "app/PageProgram.sharp";

/// The file of the class whose `main` answers each request.
const WEB: &[u8] = b"app/Web.sharp";

/// The app's files that the browser runs, each as the browser runs it, before its views are drawn.
struct Browsed {
    files: BTreeMap<Vec<u8>, File>,
    /// The views among them.
    views: BTreeSet<FileId>,
}

/// Leaves of the app what its pages run in the browser, with the class the browser runs in place of each view, which
/// the analysis of `server` has the types of, and writes each into the folder `sources`. Gives the file of the class whose `main` shows the first page.
///
/// Gives the mistakes of the views in place of it where there are any.
pub(crate) fn draw_views(
    server: &mut Server,
    sources: Option<&Path>,
) -> Result<Result<String, IssueCollection>, Error> {
    let app: Vec<Arc<File>> = server.database().files().filter(|file| is_compiled(file, false)).collect();
    let web = app.iter().find(|file| file.name.as_ref() == WEB);
    let browsed = web.map_or_else(|| one_page(&app), |web| routed(&app, web));
    let drawn = server.checked_programs(
        |file| browsed.views.contains(&file.id),
        |checked, codebase| {
            let file = checked.file();
            let facts = front::view_facts(checked, codebase);
            let Drawn { source, problems } =
                lower_page(file.contents(), &class_name(file), namespace(file).as_deref(), &facts, &file.components());
            let name = file.name.strip_suffix(b"html").unwrap_or(&file.name).to_vec();
            let issues = problems.into_iter().map(|(place, message)| mistake(file, place, message));

            (like(file, name, source), IssueCollection::from(issues.collect::<Vec<_>>()))
        },
    )?;
    let (mut views, mut mistakes) = (Vec::new(), IssueCollection::new());
    mistakes.extend(unheard(app.iter().filter(|file| !browsed.views.contains(&file.id))));
    for (view, issues) in drawn.into_iter().flatten() {
        views.push(view);
        mistakes.extend(issues);
    }
    if !mistakes.is_empty() {
        return Ok(Err(mistakes));
    }
    let database = server.database_mut();
    for file in &app {
        database.delete(file.id);
    }
    for file in browsed.files.into_values().chain(views) {
        // Its parts are the app's, which the build of the whole app checks: here each may have lost what used it. The
        // analysis knows a file by its contents, so these are another's.
        let mut file = like(&file, file.name.to_vec(), [file.contents(), b"\n"].concat());
        file.is_application = false;
        if let Some(sources) = sources {
            let path = sources.join(String::from_utf8_lossy(&file.name).as_ref());
            let written = path.parent().map_or(Ok(()), std::fs::create_dir_all);
            written
                .and_then(|()| std::fs::write(&path, file.contents()))
                .map_err(|error| DatabaseError::io(IOAction::WriteFile, &path, error))?;
        }
        database.add(file);
    }

    Ok(Ok(PROGRAM.to_owned()))
}

/// The mistake at a place of the view.
fn mistake(view: &File, place: Range<usize>, message: String) -> Issue {
    let at = |offset: usize| {
        let offset = offset as u32;

        Position::new(view.lowered().map_or(offset, |lowered| lowered.past_source(offset)))
    };

    Issue::error(message).with_annotation(Annotation::primary(Span::new(view.id, at(place.start), at(place.end))))
}

/// The events of the views that no page in the browser shows, which would never be heard.
pub(crate) fn unheard<'file>(views: impl Iterator<Item = &'file Arc<File>>) -> Vec<Issue> {
    let heard = |file: &&Arc<File>| is_markup_name(&file.name) && file.name.starts_with(b"app/");

    views
        .filter(heard)
        .filter_map(|view| {
            let place = first_event(view.contents())?;
            let event = String::from_utf8_lossy(&view.contents()[place.clone()]).into_owned();
            let message = format!(
                "No page that runs in the browser shows this view, so its `{event}` is never heard: start the page that shows it with `@rendermode InteractiveWebAssembly`."
            );

            Some(mistake(view, place, message))
        })
        .collect()
}

/// A file with other contents, as `file` is in the project.
fn like(file: &File, name: Vec<u8>, source: impl Into<Vec<u8>>) -> File {
    let mut made = File::new(Cow::Owned(name), file.file_type, None, Cow::Owned(source.into()));
    made.folder_namespace.clone_from(&file.folder_namespace);

    made
}

/// What a project with no web entry runs: its one page.
fn one_page(app: &[Arc<File>]) -> Browsed {
    let Some(page) = app.iter().find(|file| is_page(file)) else {
        return Browsed { files: BTreeMap::new(), views: BTreeSet::new() };
    };
    let class = class_name(page);
    let import = namespace(page).map_or_else(String::new, |namespace| format!("import {namespace}.{class};\n"));
    let program = format!(
        "namespace App;\n\nimport Sharp.Browser.Dom;\n{import}\npublic class PageProgram\n{{\n    public void main()\n    {{\n        const page = new {class}();\n        Dom.show(() => page.pageDraw(), false);\n    }}\n}}\n"
    );

    Browsed::of(
        app,
        File::new(Cow::Borrowed(PROGRAM.as_bytes()), FileType::Host, None, Cow::Owned(program.into_bytes())),
        BTreeMap::new(),
    )
}

/// What a web app runs: the routes of its pages, the pages, and what those use.
fn routed(app: &[Arc<File>], web: &File) -> Browsed {
    let pages: BTreeSet<Vec<u8>> = app.iter().filter(|file| is_page(file)).flat_map(|file| names_of(file)).collect();
    let (source, services) = routes::of_browser(web, |name| pages.contains(name));
    let program = like(web, PROGRAM.as_bytes().to_vec(), source);
    let program = like(web, PROGRAM.as_bytes().to_vec(), routes::with_used_services(&program));
    let asking = app
        .iter()
        .filter_map(|file| {
            let class = names_of(file).into_iter().find(|name| services.contains_key(name))?;

            Some((file.id, like(file, file.name.to_vec(), routes::asking(file, &services[&class], web))))
        })
        .collect();
    let mut browsed = Browsed::of(app, program, asking);
    for module in app.iter().filter(|file| is_module(file)) {
        let named: BTreeSet<Vec<u8>> = browsed.files.values().flat_map(routes::named_in).collect();
        if let Some(source) = routes::bound(module, &services, |class| named.contains(class)) {
            browsed.files.insert(module.name.to_vec(), like(module, module.name.to_vec(), source));
        }
    }

    browsed
}

fn is_page(file: &File) -> bool {
    is_markup_name(&file.name) && file.contents().starts_with(RENDER_MODE)
}

fn is_module(file: &File) -> bool {
    file.name.ends_with(b"/Module.sharp")
}

/// The classes the file declares, in lowercase.
fn names_of(file: &File) -> Vec<Vec<u8>> {
    declared_classes(file).into_iter().map(|name| name.to_ascii_lowercase()).collect()
}

impl Browsed {
    /// The program, and every file of the app it names a class of, and so on. `replaced` holds the files the browser
    /// runs as others.
    fn of(app: &[Arc<File>], program: File, mut replaced: BTreeMap<FileId, File>) -> Self {
        let mut declared: HashMap<Vec<u8>, usize> = HashMap::default();
        let modules: Vec<&Arc<File>> = app.iter().filter(|file| is_module(file)).collect();
        for (place, file) in app.iter().enumerate() {
            // The program has the web entry's class.
            if file.name.as_ref() != WEB {
                declared.extend(names_of(file).into_iter().map(|name| (name, place)));
            }
        }
        let mut named: BTreeSet<Vec<u8>> = BTreeSet::new();
        let mut next = routes::named_in(&program);
        let mut browsed = Self { files: BTreeMap::new(), views: BTreeSet::new() };
        browsed.files.insert(program.name.to_vec(), program);
        while let Some(name) = next.pop() {
            if !named.insert(name.clone()) {
                continue;
            }
            // What a module makes for the service.
            next.extend(modules.iter().flat_map(|module| routes::made_by(module, |service| service == name)));
            let Some(file) = declared.get(&name).map(|&place| &app[place]) else {
                continue;
            };
            if is_markup_name(&file.name) {
                if browsed.views.insert(file.id) {
                    next.extend(routes::named_in(file));
                }
            } else if !browsed.files.contains_key(file.name.as_ref()) {
                let held = replaced.remove(&file.id).unwrap_or_else(|| (**file).clone());
                next.extend(routes::named_in(&held));
                browsed.files.insert(file.name.to_vec(), held);
            }
        }

        browsed
    }
}

/// The name of the class of a view.
fn class_name(file: &File) -> String {
    let name = file.name.rsplit(|byte| *byte == b'/').next().unwrap_or_default();

    String::from_utf8_lossy(name.strip_suffix(b".sharphtml").unwrap_or(name)).into_owned()
}

fn namespace(file: &File) -> Option<String> {
    match &file.folder_namespace {
        Some(FolderNamespace::Namespace(namespace)) => Some(namespace.to_string()),
        _ => None,
    }
}
