//! Spec section 35: a PHP# file of a project is under `app/` or `tests/`. A project holds that shape once it loads, so
//! the build refuses a file outside it before any analysis, as a package manager refuses a bad layout before it builds.

use std::sync::Arc;

use mago_analyzer::code::IssueCode;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::Position;
use mago_span::Span;

const WEB_ENTRY_FILE: &str = "app/Web.sharp";

/// The `project-shape` error of each PHP# file of the project in `database` that is outside `app/` and `tests/`, in the
/// order of their paths. A file under `vendor/` is a package's, never the project's, and one under `.sharp/` is the compiled
/// folder's, which holds the program `sharp database update` generates for its run. `hosts` holds the file of each
/// `extra.sharp.extension-hosts` entry, relative to the project's root: a refused file in the folder of one is that host's code,
/// which the host loads from its own folder, so its error names the move of the folder whole and of the host's `file`.
/// `app_namespace` is the namespace whose folder is `app/`, as the project's PSR-4 entry for it says: under it, a
/// folder's namespace is its path, so the host's folder moves to the folder of the namespace its code declares.
/// `autoload` holds what `composer.json`'s autoload names: a refused file or host folder its classmap or files list
/// names gets that entry's edit beside its move, since `composer dump-autoload` fails on an entry naming a moved file.
pub(crate) fn files_outside_the_shape(
    database: &impl DatabaseReader,
    hosts: &[String],
    app_namespace: Option<&str>,
    autoload: &Autoload,
) -> Vec<Issue> {
    let mut outside: Vec<_> = database
        .files()
        .filter(|file| file.is_project)
        .map(|file| (String::from_utf8_lossy(&file.name).into_owned(), file))
        .filter(|(name, _)| !["app/", "tests/", "vendor/", ".sharp/"].iter().any(|folder| name.starts_with(folder)))
        .collect();
    outside.sort_by(|(left, _), (right, _)| left.cmp(right));
    let has_web_entry_file = database.files().any(|file| file.name.as_ref() == WEB_ENTRY_FILE.as_bytes());

    outside
        .iter()
        .map(|(name, file)| {
            let message = match hosts.iter().find_map(|host| {
                let folder = host.rsplit_once('/')?.0;
                name.strip_prefix(folder)?.starts_with('/').then_some((folder, host))
            }) {
                Some((folder, host)) => {
                    let host_file = &host[folder.len() + 1..];
                    let relative = &name[folder.len() + 1..];
                    let namespace = folder_namespace(relative, file.contents());
                    match (app_namespace, namespace.as_deref()) {
                        (Some(root), Some(namespace)) if !is_inside(namespace, root) => {
                            renamed_host_code(database, &outside, autoload, name, folder, host_file, namespace, root)
                        }
                        _ => {
                            let moved = app_namespace
                                .zip(namespace.as_deref())
                                .and_then(|(root, namespace)| inside_folder(namespace, root))
                                .unwrap_or_else(|| beside_app(folder).to_owned());
                            format!(
                                "`{name}` is host code outside app/ and tests/. Move `{folder}/`, the host's file with its code, to `app/{moved}/`{}{}, and set `file = \"app/{moved}/{host_file}\"` in composer.json's extra.sharp.extension-hosts.",
                                folder_renames(&outside, folder),
                                entry_change(autoload, &format!("{folder}/"), &format!("app/{moved}/")),
                            )
                        }
                    }
                }
                None => match web_entry_class(file.contents()) {
                    Some(_) if has_web_entry_file => {
                        let change = match autoload.listed.iter().find(|(path, _)| path == name) {
                            Some((path, key)) => format!(", delete it, and delete `{path}` from composer.json's {key}"),
                            None => ", and delete it".to_owned(),
                        };

                        format!(
                            "`{name}` is a second web entry. The app has one, {WEB_ENTRY_FILE}. Move what its main does into {WEB_ENTRY_FILE}'s{change}."
                        )
                    }
                    Some(class) => {
                        let rename = if class == "Web" { String::new() } else { format!(", rename its class {class} to Web") };
                        let change = entry_change(autoload, name, WEB_ENTRY_FILE)
                            .replacen(", change", ", and change", 1)
                            .replacen(", delete", ", and delete", 1);

                        format!("`{name}` is the web entry, outside app/ and tests/. Move it to {WEB_ENTRY_FILE}{rename}{change}.")
                    }
                    None => {
                        let moved = format!("app/{}", beside_app(name));
                        let change = entry_change(autoload, name, &moved)
                            .replacen(", change", ", and change", 1)
                            .replacen(", delete", ", and delete", 1);

                        format!("`{name}` is outside app/ and tests/. Move it to {moved}{change}.")
                    }
                },
            };
            let start = Position::new(0);

            Issue::error(message).with_code(IssueCode::ProjectShape.as_str()).with_annotation(
                Annotation::primary(Span::new(file.id, start, start))
                    .with_message("This file is outside the project's shape."),
            )
        })
        .collect()
}

/// What `composer.json`'s autoload names: each path its `classmap` and `files` lists hold, with the key that holds it,
/// as `autoload.classmap`, and each folder its `psr-4` maps.
#[derive(Debug, Default)]
pub(crate) struct Autoload {
    pub(crate) listed: Vec<(String, String)>,
    pub(crate) psr4_folders: Vec<String>,
}

/// The edit of the entry of `autoload` that names `from`, written with or without its trailing slash, once its file moves
/// to `to`: deleted when a PSR-4 folder holds `to`, since PSR-4 then loads it, and changed to `to` otherwise, as
/// `, change `from` to `to` in composer.json's autoload.classmap`. Nothing when no entry names `from`.
fn entry_change(autoload: &Autoload, from: &str, to: &str) -> String {
    let Some((path, key)) =
        autoload.listed.iter().find(|(path, _)| path.trim_end_matches('/') == from.trim_end_matches('/'))
    else {
        return String::new();
    };
    let loaded = autoload.psr4_folders.iter().any(|folder| {
        let folder = folder.trim_end_matches('/');
        !folder.is_empty() && to.starts_with(&format!("{folder}/"))
    });

    if loaded {
        format!(", delete `{path}` from composer.json's {key}")
    } else {
        format!(", change `{path}` to `{to}` in composer.json's {key}")
    }
}

/// The `project-shape` error of a `tests/` folder in `workspace` that holds PHP# files when no entry of `autoload` names
/// it: the build reads only the folders the autoload names, so it would skip the tests without a word.
pub(crate) fn unlisted_tests(workspace: &std::path::Path, autoload: &Autoload) -> Option<Issue> {
    let listed = autoload.listed.iter().map(|(path, _)| path).chain(&autoload.psr4_folders).any(|path| {
        let path = path.trim_start_matches("./").trim_end_matches('/');
        path == "tests" || path.starts_with("tests/")
    });
    if listed || !holds_sharp_files(&workspace.join("tests")) {
        return None;
    }

    Some(Issue::error(
        "`tests/` holds PHP# files that composer.json's autoload-dev doesn't list, so the build never reads them. Add \"autoload-dev\": {\"psr-4\": {\"Tests\\\\\": \"tests/\"}} to composer.json.",
    )
    .with_code(IssueCode::ProjectShape.as_str()))
}

/// Whether `folder` or a folder under it holds a `.sharp` or `.sharphtml` file.
fn holds_sharp_files(folder: &std::path::Path) -> bool {
    std::fs::read_dir(folder).into_iter().flatten().flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            return holds_sharp_files(&path);
        }

        path.extension().is_some_and(|extension| extension == "sharp" || extension == "sharphtml")
    })
}

/// The class a PHP# file's `contents` declare when it is a web entry, a class whose `main` takes the `HttpContext`, spec
/// section 8's web front controller, read from its text since the check runs before the analysis.
fn web_entry_class(contents: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(contents).ok()?;
    let main = text.find(" main(")?;
    let parameter = text[main + " main(".len()..].trim_start();
    let parameter = parameter.split(|c: char| c.is_whitespace() || c == ')').next()?;
    if parameter.rsplit('.').next()? != "HttpContext" {
        return None;
    }
    let class = text[..main].rfind("class ")?;

    text[class + "class ".len()..].split(|c: char| !(c.is_alphanumeric() || c == '_')).next()
}

/// The path under `app/` that `path` moves to: the path past its first folder.
fn beside_app(path: &str) -> &str {
    path.split_once('/').map_or(path, |(_, rest)| rest)
}

/// The namespace of the folder that holds `relative`, a PHP# file's path within it, as the file's `contents` declare it:
/// the file's namespace without one part for each folder between them.
fn folder_namespace(relative: &str, contents: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(contents).ok()?;
    let declared = text.lines().find_map(|line| line.trim().strip_prefix("namespace "))?.trim_end_matches(';').trim();
    let mut parts: Vec<&str> = declared.split('.').collect();
    parts.truncate(parts.len().checked_sub(relative.matches('/').count())?);

    (!parts.is_empty()).then(|| parts.join("."))
}

/// Whether `namespace` is `root` or inside it.
fn is_inside(namespace: &str, root: &str) -> bool {
    namespace.strip_prefix(root).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// The folder under `app/` that holds `namespace`, inside `root`: its path past `root`, one folder for each part.
fn inside_folder(namespace: &str, root: &str) -> Option<String> {
    let rest = namespace.strip_prefix(root)?.strip_prefix('.')?;

    Some(rest.replace('.', "/"))
}

/// The refusal of `name`, a PHP# file of the host whose `host_file` is in `folder`, when the folder's `namespace` is
/// outside the app's `root`: no folder under `app/` holds it, so the one clean move takes the folder to `app/` under its
/// own name in PascalCase and renames the namespace to that folder's, in the folder's PHP# files and in each plain PHP
/// file of the project that names it.
#[allow(clippy::too_many_arguments, reason = "each is one fact of the refusal it writes")]
fn renamed_host_code(
    database: &impl DatabaseReader,
    outside: &[(String, Arc<File>)],
    autoload: &Autoload,
    name: &str,
    folder: &str,
    host_file: &str,
    namespace: &str,
    root: &str,
) -> String {
    let moved = pascal_case(folder.rsplit('/').next().unwrap_or(folder));
    let renamed = format!("{root}.{moved}");
    let sharp_files = outside.iter().filter(|(other, _)| other.starts_with(&format!("{folder}/"))).count();
    let php_names = [namespace.replace('.', "\\"), namespace.replace('.', "\\\\")];
    let mut naming: Vec<String> = database
        .files()
        .map(|file| (String::from_utf8_lossy(&file.name).into_owned(), file))
        .filter(|(other, _)| other.ends_with(".php") && !other.starts_with("vendor/") && !other.starts_with(".sharp/"))
        .filter(|(_, file)| {
            let text = String::from_utf8_lossy(file.contents());
            php_names.iter().any(|php_name| {
                text.match_indices(php_name.as_str()).any(|(at, _)| {
                    let after = text[at + php_name.len()..].chars().next();
                    let before = text[..at].chars().next_back();
                    !before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '\\')
                        && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
                })
            })
        })
        .map(|(other, _)| other)
        .collect();
    naming.sort();
    let plain = if naming.is_empty() {
        String::new()
    } else {
        format!(
            " and in the plain PHP that names it ({})",
            naming.iter().map(|file| format!("`{file}`")).collect::<Vec<_>>().join(", ")
        )
    };
    let count = if sharp_files == 1 { "its file".to_owned() } else { format!("its {sharp_files} files") };

    format!(
        "`{name}` declares namespace `{namespace}`, outside the app's `{root}`. Move `{folder}/` to `app/{moved}/`{}, rename namespace `{namespace}` to `{renamed}` in {count}{plain}{}, and set `file = \"app/{moved}/{host_file}\"` in composer.json's extra.sharp.extension-hosts.",
        folder_renames(outside, folder),
        entry_change(autoload, &format!("{folder}/"), &format!("app/{moved}/")),
    )
}

/// The renames the folders under the host's `folder` need, among the PHP# files `outside` the shape, so that under
/// `app/` each folder holds the part of the namespace its files declare: each folder whose name differs from that part,
/// by its path within `folder`, to the path of the parts, deepest first, or nothing when every folder holds its part.
fn folder_renames(outside: &[(String, Arc<File>)], folder: &str) -> String {
    let mut renames = std::collections::BTreeSet::new();
    for (name, file) in outside {
        let Some(relative) = name.strip_prefix(folder).and_then(|rest| rest.strip_prefix('/')) else {
            continue;
        };
        let folders: Vec<&str> = relative.split('/').collect();
        let folders = &folders[..folders.len() - 1];
        let Some(declared) = std::str::from_utf8(file.contents())
            .ok()
            .and_then(|text| text.lines().find_map(|line| line.trim().strip_prefix("namespace ")))
            .map(|declared| declared.trim_end_matches(';').trim().to_owned())
        else {
            continue;
        };
        let parts: Vec<&str> = declared.split('.').collect();
        let Some(parts) = parts.len().checked_sub(folders.len()).map(|start| &parts[start..]) else {
            continue;
        };
        for depth in 0..folders.len() {
            if folders[depth] != parts[depth] {
                renames.insert((std::cmp::Reverse(depth), folders[..=depth].join("/"), parts[..=depth].join("/")));
            }
        }
    }
    let renames: Vec<String> = renames.into_iter().map(|(_, from, to)| format!("`{from}/` to `{to}/`")).collect();
    match renames.len() {
        0 => String::new(),
        1 => format!(", rename its folder {}", renames[0]),
        _ => format!(", rename its folders {}", renames.join(", ")),
    }
}

/// `name` in PascalCase: each of its words, split at each character that is no letter or digit, with its first letter
/// upper case.
fn pascal_case(name: &str) -> String {
    name.split(|c: char| !c.is_alphanumeric())
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map(|first| first.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
        })
        .collect()
}
