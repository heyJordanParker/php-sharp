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
/// Each error comes with the fixes `sharp format` applies for it, none when only a person can make the change.
pub(crate) fn files_outside_the_shape(
    database: &impl DatabaseReader,
    hosts: &[String],
    app_namespace: Option<&str>,
    autoload: &Autoload,
) -> Vec<(Issue, Vec<ShapeFix>)> {
    let mut outside: Vec<_> = database
        .files()
        .filter(|file| file.is_application)
        .map(|file| (String::from_utf8_lossy(&file.name).into_owned(), file))
        .filter(|(name, _)| !["app/", "tests/", "vendor/", ".sharp/"].iter().any(|folder| name.starts_with(folder)))
        .collect();
    outside.sort_by(|(left, _), (right, _)| left.cmp(right));
    let has_web_entry_file = database.files().any(|file| file.name.as_ref() == WEB_ENTRY_FILE.as_bytes());

    outside
        .iter()
        .map(|(name, file)| {
            let (message, fixes) = match hosts.iter().find_map(|host| {
                let folder = host.rsplit_once('/')?.0;
                name.strip_prefix(folder)?.starts_with('/').then_some((folder, host))
            }) {
                Some((folder, host)) => {
                    let host_file = &host[folder.len() + 1..];
                    let relative = &name[folder.len() + 1..];
                    let namespace = folder_namespace(relative, file.contents());
                    match (app_namespace, namespace.as_deref()) {
                        (Some(root), Some(namespace)) if !is_inside(namespace, root) => {
                            renamed_host_code(database, &outside, autoload, name, folder, host, namespace, root)
                        }
                        _ => {
                            let moved = app_namespace
                                .zip(namespace.as_deref())
                                .and_then(|(root, namespace)| inside_folder(namespace, root))
                                .unwrap_or_else(|| beside_app(folder).to_owned());
                            let renames = folder_renames(&outside, folder);
                            let fixes = host_move_fixes(&outside, autoload, folder, host, &format!("app/{moved}"));
                            let message = format!(
                                "`{name}` is host code outside app/ and tests/. Move `{folder}/`, the host's file with its code, to `app/{moved}/`{renames}{}, and set `file = \"app/{moved}/{host_file}\"` in composer.json's extra.sharp.extension-hosts.",
                                entry_change(autoload, &format!("{folder}/"), &format!("app/{moved}/")),
                            );

                            (message, fixes)
                        }
                    }
                }
                None => match web_entry_class(file.contents()) {
                    Some(_) if has_web_entry_file => {
                        let change = match autoload.listed.iter().find(|(path, _)| path == name) {
                            Some((path, key)) => format!(", delete it, and delete `{path}` from composer.json's {key}"),
                            None => ", and delete it".to_owned(),
                        };

                        let message = format!(
                            "`{name}` is a second web entry. The app has one, {WEB_ENTRY_FILE}. Move what its main does into {WEB_ENTRY_FILE}'s{change}."
                        );

                        (message, Vec::new())
                    }
                    Some(class) => {
                        let rename = if class == "Web" { String::new() } else { format!(", rename its class {class} to Web") };
                        let change = entry_change(autoload, name, WEB_ENTRY_FILE)
                            .replacen(", change", ", and change", 1)
                            .replacen(", delete", ", and delete", 1);

                        let message = format!(
                            "`{name}` is the web entry, outside app/ and tests/. Move it to {WEB_ENTRY_FILE}{rename}{change}."
                        );
                        let fixes = [ShapeFix::Move { from: name.clone(), to: WEB_ENTRY_FILE.to_owned() }]
                            .into_iter()
                            .chain((class != "Web").then(|| ShapeFix::RenameClass {
                                file: WEB_ENTRY_FILE.to_owned(),
                                from: class.to_owned(),
                                to: "Web".to_owned(),
                            }))
                            .chain(entry_fix(autoload, name, WEB_ENTRY_FILE))
                            .collect();

                        (message, fixes)
                    }
                    None => {
                        let moved = format!("app/{}", beside_app(name));
                        let change = entry_change(autoload, name, &moved)
                            .replacen(", change", ", and change", 1)
                            .replacen(", delete", ", and delete", 1);

                        let message = format!("`{name}` is outside app/ and tests/. Move it to {moved}{change}.");
                        let fixes = [ShapeFix::Move { from: name.clone(), to: moved.clone() }]
                            .into_iter()
                            .chain(entry_fix(autoload, name, &moved))
                            .collect();

                        (message, fixes)
                    }
                },
            };
            let start = Position::new(0);
            let issue = Issue::error(message).with_code(IssueCode::ProjectShape.as_str()).with_annotation(
                Annotation::primary(Span::new(file.id, start, start))
                    .with_message("This file is outside the project's shape."),
            );

            (issue, fixes)
        })
        .collect()
}

/// A change `sharp format` makes to bring a project to its shape, the one a `project-shape` error names, with each path
/// relative to the project's root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ShapeFix {
    /// Moves the file or folder `from` to `to`.
    Move { from: String, to: String },
    /// Renames the class `from` that `file` declares to `to`.
    RenameClass { file: String, from: String, to: String },
    /// Changes `entry` of `composer.json`'s list `key`, as `autoload.classmap`, to `to`, or deletes it when `to` is none.
    Entry { key: String, entry: String, to: Option<String> },
    /// Lists `tests/` in `composer.json`'s `autoload-dev`, under the namespace `Tests`.
    ListTests,
    /// Sets the `file` of the extension host whose `file` is `from` to `to`.
    HostFile { from: String, to: String },
    /// Renames the folder `folder` to `name`, in the folder that holds it.
    RenameFolder { folder: String, name: String },
    /// Renames the namespace `from` to `to` in each PHP# and PHP file under `folder` and in each of `files`, as PHP# and
    /// plain PHP write it.
    RenameNamespace { folder: String, files: Vec<String>, from: String, to: String },
}

/// The fix of the entry of `autoload` that names `from` once its file moves to `to`, as [`entry_change`] names it.
fn entry_fix(autoload: &Autoload, from: &str, to: &str) -> Option<ShapeFix> {
    let (entry, key) =
        autoload.listed.iter().find(|(path, _)| path.trim_end_matches('/') == from.trim_end_matches('/'))?;
    let loaded = autoload.psr4_folders.iter().any(|folder| {
        let folder = folder.trim_end_matches('/');
        !folder.is_empty() && to.starts_with(&format!("{folder}/"))
    });

    Some(ShapeFix::Entry { key: key.clone(), entry: entry.clone(), to: (!loaded).then(|| to.to_owned()) })
}

/// Applies `fixes` to the project at `workspace`, in order, and gives a line for each change it made. A move whose
/// source is gone, as the second file of a host folder that moved whole, changes nothing. Each PSR-4 folder a moved
/// file leaves for `app/` points at the folder it moved to, as the move keeps the file's path under it.
///
/// # Errors
///
/// Returns the error of reading or writing a file of the project.
pub(crate) fn apply(workspace: &std::path::Path, fixes: &[ShapeFix]) -> std::io::Result<Vec<String>> {
    let manifest_path = workspace.join("composer.json");
    let sharp_toml_path = workspace.join(mago_database::project::FILE);
    let held_sharp_toml = std::fs::read_to_string(&sharp_toml_path).ok();
    let mut sharp_toml = held_sharp_toml.clone();
    let mut manifest: serde_json::Value = std::fs::read(&manifest_path)
        .ok()
        .and_then(|manifest| serde_json::from_slice(&manifest).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    let mut lines = Vec::new();
    let mut moves = Vec::new();
    for fix in fixes {
        match fix {
            ShapeFix::Move { from, to } => {
                let source = workspace.join(from);
                if !source.exists() {
                    continue;
                }
                let target = workspace.join(to);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::rename(&source, &target)?;
                lines.push(format!("Moved {from} to {to}."));
                moves.push((from.as_str(), to.as_str()));
            }
            ShapeFix::RenameClass { file, from, to } => {
                let path = workspace.join(file);
                let text = std::fs::read_to_string(&path)?;
                let declaration = format!("class {from}");
                let renamed = text.match_indices(&declaration).find(|(at, _)| {
                    !text[at + declaration.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_')
                });
                if let Some((at, _)) = renamed {
                    let text = format!("{}class {to}{}", &text[..at], &text[at + declaration.len()..]);
                    std::fs::write(&path, text)?;
                    lines.push(format!("Renamed the class {from} of {file} to {to}."));
                }
            }
            ShapeFix::Entry { key, entry, to } => {
                let Some((section, list)) = key.split_once('.') else {
                    continue;
                };
                let Some(autoload) = manifest.get_mut(section).and_then(serde_json::Value::as_object_mut) else {
                    continue;
                };
                let Some(entries) = autoload.get_mut(list).and_then(serde_json::Value::as_array_mut) else {
                    continue;
                };
                let Some(at) = entries.iter().position(|held| held.as_str() == Some(entry)) else {
                    continue;
                };
                match to {
                    Some(to) => {
                        entries[at] = serde_json::Value::from(to.as_str());
                        lines.push(format!("Changed {entry} to {to} in composer.json's {key}."));
                    }
                    None => {
                        entries.remove(at);
                        if entries.is_empty() {
                            autoload.remove(list);
                        }
                        lines.push(format!("Deleted {entry} from composer.json's {key}."));
                    }
                }
            }
            ShapeFix::ListTests => {
                let psr4 = object_at(&mut manifest, &["autoload-dev", "psr-4"]);
                psr4.insert("Tests\\".to_owned(), serde_json::Value::from("tests/"));
                lines.push("Listed tests/ in composer.json's autoload-dev.".to_owned());
            }
            ShapeFix::RenameFolder { folder, name } => {
                let source = workspace.join(folder);
                let Some(parent) = source.parent().filter(|_| source.is_dir()) else {
                    continue;
                };
                // A rename that changes only a letter's case goes through another name, which a file system that
                // ignores case needs.
                let moving = parent.join(".moving");
                std::fs::rename(&source, &moving)?;
                std::fs::rename(&moving, parent.join(name))?;
                lines.push(format!("Renamed the folder {folder} to {name}."));
            }
            ShapeFix::RenameNamespace { folder, files, from, to } => {
                let forms = [
                    (from.clone(), to.clone()),
                    (from.replace('.', "\\"), to.replace('.', "\\")),
                    (from.replace('.', "\\\\"), to.replace('.', "\\\\")),
                ];
                let mut paths: Vec<std::path::PathBuf> = files.iter().map(|file| workspace.join(file)).collect();
                paths.extend(code_files(&workspace.join(folder)));
                paths.sort();
                paths.dedup();
                for path in &paths {
                    let Ok(text) = std::fs::read_to_string(path) else {
                        continue;
                    };
                    let renamed = forms.iter().fold(text.clone(), |text, (from, to)| text.replace(from.as_str(), to));
                    if renamed != text {
                        std::fs::write(path, renamed)?;
                    }
                }
                lines.push(format!("Renamed the namespace {from} to {to} in {} files.", paths.len()));
            }
            ShapeFix::HostFile { from, to } if sharp_toml.is_some() => {
                let text = sharp_toml.take().unwrap_or_default();
                let (text, set) = set_host_file(&text, from, to);
                lines.extend((0..set).map(|_| format!("Set the extension host's file {from} to {to}.")));
                sharp_toml = Some(text);
            }
            ShapeFix::HostFile { from, to } => {
                let hosts = object_at(&mut manifest, &["extra", "sharp", "extension-hosts"]);
                for host in hosts.values_mut().filter_map(serde_json::Value::as_object_mut) {
                    if host.get("file").and_then(serde_json::Value::as_str) == Some(from) {
                        host.insert("file".to_owned(), serde_json::Value::from(to.as_str()));
                        lines.push(format!("Set the extension host's file {from} to {to}."));
                    }
                }
            }
        }
    }
    // What the class map leaves out stays left out where its folder moved.
    for section in ["autoload", "autoload-dev"].into_iter().filter(|_| sharp_toml.is_none()) {
        let excluded =
            manifest.get_mut(section).and_then(|autoload| autoload.get_mut("exclude-from-classmap")?.as_array_mut());
        for path in excluded.into_iter().flatten() {
            let Some(held) = path.as_str() else {
                continue;
            };
            let moved = moves.iter().find_map(|(from, to)| {
                let rest = held.strip_prefix(*from)?.strip_prefix('/')?;
                Some(format!("{to}/{rest}"))
            });
            if let Some(moved) = moved {
                lines.push(format!("Changed {held} to {moved} in composer.json's {section}.exclude-from-classmap."));
                *path = serde_json::Value::from(moved);
            }
        }
    }
    // A sharp.toml project's sources are app/ and its tests tests/, so a move into them changes no map.
    for section in ["autoload", "autoload-dev"].into_iter().filter(|_| sharp_toml.is_none()) {
        let Some(psr4) = manifest.get_mut(section).and_then(|autoload| autoload.get_mut("psr-4")?.as_object_mut())
        else {
            continue;
        };
        for path in psr4.values_mut() {
            let Some(held) = path.as_str() else {
                continue;
            };
            let folder = format!("{}/", held.trim_end_matches('/'));
            let moved = moves.iter().find_map(|(from, to)| {
                let rest = from.strip_prefix(folder.as_str())?;
                to.strip_suffix(rest).filter(|base| base.ends_with('/') && !rest.is_empty())
            });
            if let Some(moved) = moved.filter(|moved| *moved != folder) {
                lines.push(format!("Changed the PSR-4 folder {held} to {moved} in composer.json's {section}."));
                *path = serde_json::Value::from(moved);
            }
        }
    }
    if let Some(text) = sharp_toml.filter(|text| held_sharp_toml.as_ref() != Some(text)) {
        std::fs::write(&sharp_toml_path, text)?;
    } else if !lines.is_empty() && held_sharp_toml.is_none() {
        std::fs::write(&manifest_path, serde_json::to_string_pretty(&manifest).map_err(std::io::Error::other)? + "\n")?;
    }

    Ok(lines)
}

/// `text`, a `sharp.toml`, with the `file` of each `[extension-hosts.<name>]` table that is `from` set to `to`, and how
/// many it set. Every other byte stays as written.
fn set_host_file(text: &str, from: &str, to: &str) -> (String, usize) {
    let mut table = "";
    let mut set = 0;
    let mut edited = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            table = trimmed.trim_start_matches('[').split(']').next().unwrap_or_default().trim();
        }
        let holds_from = table.starts_with("extension-hosts.")
            && trimmed
                .split_once('=')
                .is_some_and(|(key, value)| key.trim() == "file" && value.trim().trim_matches('"') == from);
        if holds_from {
            let indent = &line[..line.len() - line.trim_start().len()];
            edited.push_str(&format!("{indent}file = \"{to}\"\n"));
            set += 1;
        } else {
            edited.push_str(line);
        }
    }

    (edited, set)
}

/// Each `.sharp`, `.sharphtml` and `.php` file under `folder`.
fn code_files(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                return code_files(&path);
            }
            let code = path
                .extension()
                .is_some_and(|extension| ["sharp", "sharphtml", "php"].iter().any(|kind| extension == *kind));

            if code { vec![path] } else { Vec::new() }
        })
        .collect()
}

/// The object at `keys` under `value`, made empty where it's missing.
fn object_at<'a>(
    value: &'a mut serde_json::Value,
    keys: &[&str],
) -> &'a mut serde_json::Map<String, serde_json::Value> {
    let mut current = value;
    for key in keys {
        if !current.is_object() {
            *current = serde_json::json!({});
        }
        current = current
            .as_object_mut()
            .expect("an object")
            .entry((*key).to_owned())
            .or_insert_with(|| serde_json::json!({}));
    }
    if !current.is_object() {
        *current = serde_json::json!({});
    }

    current.as_object_mut().expect("an object")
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
pub(crate) fn unlisted_tests(workspace: &std::path::Path, autoload: &Autoload) -> Option<(Issue, Vec<ShapeFix>)> {
    let listed = autoload.listed.iter().map(|(path, _)| path).chain(&autoload.psr4_folders).any(|path| {
        let path = path.trim_start_matches("./").trim_end_matches('/');
        path == "tests" || path.starts_with("tests/")
    });
    if listed || !holds_sharp_files(&workspace.join("tests")) {
        return None;
    }

    let issue = Issue::error(
        "`tests/` holds PHP# files that composer.json's autoload-dev doesn't list, so the build never reads them. Add \"autoload-dev\": {\"psr-4\": {\"Tests\\\\\": \"tests/\"}} to composer.json.",
    )
    .with_code(IssueCode::ProjectShape.as_str());

    Some((issue, vec![ShapeFix::ListTests]))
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
    host: &str,
    namespace: &str,
    root: &str,
) -> (String, Vec<ShapeFix>) {
    let host_file = &host[folder.len() + 1..];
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

    let message = format!(
        "`{name}` declares namespace `{namespace}`, outside the app's `{root}`. Move `{folder}/` to `app/{moved}/`{}, rename namespace `{namespace}` to `{renamed}` in {count}{plain}{}, and set `file = \"app/{moved}/{host_file}\"` in composer.json's extra.sharp.extension-hosts.",
        folder_renames(outside, folder),
        entry_change(autoload, &format!("{folder}/"), &format!("app/{moved}/")),
    );
    let target = format!("app/{moved}");
    let files = naming
        .iter()
        .map(|file| match file.strip_prefix(folder).filter(|rest| rest.starts_with('/')) {
            Some(rest) => format!("{target}{rest}"),
            None => file.clone(),
        })
        .collect();
    let fixes = host_move_fixes(outside, autoload, folder, host, &target)
        .into_iter()
        .chain([ShapeFix::RenameNamespace { folder: target.clone(), files, from: namespace.to_owned(), to: renamed }])
        .collect();

    (message, fixes)
}

/// The fixes that move the host's `folder` whole to `target`, rename the folders under it as [`folder_renames`] names
/// them, change the autoload entry that names it, and set the host's `file` from `host` to its place under `target`.
fn host_move_fixes(
    outside: &[(String, Arc<File>)],
    autoload: &Autoload,
    folder: &str,
    host: &str,
    target: &str,
) -> Vec<ShapeFix> {
    let host_file = &host[folder.len() + 1..];

    [ShapeFix::Move { from: folder.to_owned(), to: target.to_owned() }]
        .into_iter()
        .chain(folder_rename_pairs(outside, folder).into_iter().map(|(from, to)| ShapeFix::RenameFolder {
            folder: format!("{target}/{from}"),
            name: to.rsplit('/').next().unwrap_or(&to).to_owned(),
        }))
        .chain(entry_fix(autoload, &format!("{folder}/"), &format!("{target}/")))
        .chain([ShapeFix::HostFile { from: host.to_owned(), to: format!("{target}/{host_file}") }])
        .collect()
}

/// The renames the folders under the host's `folder` need, among the PHP# files `outside` the shape, so that under
/// `app/` each folder holds the part of the namespace its files declare: each folder whose name differs from that part,
/// by its path within `folder`, to the path of the parts, deepest first, or nothing when every folder holds its part.
fn folder_renames(outside: &[(String, Arc<File>)], folder: &str) -> String {
    let renames: Vec<String> =
        folder_rename_pairs(outside, folder).into_iter().map(|(from, to)| format!("`{from}/` to `{to}/`")).collect();
    match renames.len() {
        0 => String::new(),
        1 => format!(", rename its folder {}", renames[0]),
        _ => format!(", rename its folders {}", renames.join(", ")),
    }
}

/// The renames of [`folder_renames`], each folder's path within `folder` and the path it takes, deepest first.
fn folder_rename_pairs(outside: &[(String, Arc<File>)], folder: &str) -> Vec<(String, String)> {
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
    renames.into_iter().map(|(_, from, to)| (from, to)).collect()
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
