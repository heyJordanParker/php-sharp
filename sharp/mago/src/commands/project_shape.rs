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
/// folder's, which holds the program `sharp database update` generates for its run.
pub(crate) fn files_outside_the_shape(database: &impl DatabaseReader) -> Vec<Issue> {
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
            let tail = name.split_once('/').map_or(name.as_str(), |(_, rest)| rest);
            let message = format!("`{name}` is outside app/ and tests/. Move it to app/{tail}.");
            let start = Position::new(0);

            Issue::error(message).with_code(IssueCode::ProjectShape.as_str()).with_annotation(
                Annotation::primary(Span::new(file.id, start, start))
                    .with_message("This file is outside the project's shape."),
            )
        })
        .collect()
}
