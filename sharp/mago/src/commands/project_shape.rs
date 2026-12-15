//! Spec section 35: a PHP# file of a project is under `app/` or `tests/`. A project holds that shape once it loads, so
//! the build refuses a file outside it before any analysis, as a package manager refuses a bad layout before it builds.

use mago_analyzer::code::IssueCode;
use mago_database::DatabaseReader;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::Position;
use mago_span::Span;

/// The `project-shape` error of each PHP# file of the project in `database` that is outside `app/` and `tests/`, in the
/// order of their paths. A file under `vendor/` is a package's, never the project's, and one under `.sharp/` is the compiled
/// folder's, which holds the program `sharp database update` generates for its run. `hosts` holds the file of each
/// `[extension-hosts]` entry, relative to the project's root: a refused file in the folder of one is that host's code,
/// which the host loads from its own folder, so its error names the move of the folder whole and of the host's `file`.
pub(crate) fn files_outside_the_shape(database: &impl DatabaseReader, hosts: &[String]) -> Vec<Issue> {
    let mut outside: Vec<_> = database
        .files()
        .filter(|file| file.is_project)
        .map(|file| (String::from_utf8_lossy(&file.name).into_owned(), file))
        .filter(|(name, _)| !["app/", "tests/", "vendor/", ".sharp/"].iter().any(|folder| name.starts_with(folder)))
        .collect();
    outside.sort_by(|(left, _), (right, _)| left.cmp(right));

    outside
        .into_iter()
        .map(|(name, file)| {
            let message = match hosts.iter().find_map(|host| {
                let folder = host.rsplit_once('/')?.0;
                name.strip_prefix(folder)?.starts_with('/').then_some((folder, host))
            }) {
                Some((folder, host)) => format!(
                    "`{name}` is host code outside app/ and tests/. Move `{folder}/`, the host's file with its code, to `app/{}/`, and set `file = \"app/{}\"` under `[extension-hosts]` in mago.toml.",
                    beside_app(folder),
                    beside_app(host),
                ),
                None => format!("`{name}` is outside app/ and tests/. Move it to app/{}.", beside_app(&name)),
            };
            let start = Position::new(0);

            Issue::error(message).with_code(IssueCode::ProjectShape.as_str()).with_annotation(
                Annotation::primary(Span::new(file.id, start, start))
                    .with_message("This file is outside the project's shape."),
            )
        })
        .collect()
}

/// The path under `app/` that `path` moves to: the path past its first folder.
fn beside_app(path: &str) -> &str {
    path.split_once('/').map_or(path, |(_, rest)| rest)
}
