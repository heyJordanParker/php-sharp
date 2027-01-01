//! What the views of an app say of the browser: which are pages that run there, and which hold an event it would hear.

use std::ffi::OsStr;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use mago_database::file::File;
use mago_database::markup::first_event;
use mago_database::markup::is_markup_name;
use mago_database::markup::runs_in_browser;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::Position;
use mago_span::Span;

/// Whether the project has a page that runs in the browser, or a view that needs one.
pub(crate) fn has_pages(root: &Path) -> bool {
    fn any(folder: &Path) -> bool {
        std::fs::read_dir(folder).into_iter().flatten().flatten().any(|entry| {
            let path = entry.path();
            if path.is_dir() {
                return any(&path);
            }

            path.extension() == Some(OsStr::new("sharphtml"))
                && std::fs::read(&path).is_ok_and(|view| runs_in_browser(&view) || first_event(&view).is_some())
        })
    }

    any(&root.join("app"))
}

/// Whether the file is a page that runs in the browser.
pub(crate) fn is_page(file: &File) -> bool {
    is_markup_name(&file.name) && runs_in_browser(file.contents())
}

/// The mistake at a place of the view.
pub(crate) fn mistake(view: &File, place: Range<usize>, message: String) -> Issue {
    let at = |offset: usize| {
        let offset = offset as u32;

        Position::new(view.lowered().map_or(offset, |lowered| lowered.past_source(offset)))
    };

    Issue::error(message).with_annotation(Annotation::primary(Span::new(view.id, at(place.start), at(place.end))))
}

/// The events of the app's views that no page in the browser shows, which `heard` says of each, so none is ever heard.
/// A view that nothing uses yet, as a component `sharp` just added, has no page to run in.
pub(crate) fn unheard(app: &[Arc<File>], heard: impl Fn(&File) -> bool) -> Vec<Issue> {
    let is_used = |view: &File| {
        let name = view.name.rsplit(|byte| *byte == b'/').next().unwrap_or_default();
        let name = name.strip_suffix(b".sharphtml").unwrap_or(name);
        let names = |file: &Arc<File>| {
            let source = file.contents();
            let is_part = |at: usize| source.get(at).is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_');

            (source.windows(name.len()).enumerate())
                .any(|(at, word)| word == name && !is_part(at + name.len()) && !at.checked_sub(1).is_some_and(is_part))
        };

        app.iter().any(|file| file.id != view.id && names(file))
    };

    app.iter()
        .filter(|view| is_markup_name(&view.name) && view.name.starts_with(b"app/") && !heard(view))
        .filter(|view| is_used(view))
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
