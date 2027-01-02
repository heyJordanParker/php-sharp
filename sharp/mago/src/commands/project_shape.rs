//! Spec section 35: a PHP# file of a project is under `app/` or `tests/`. A project holds that shape once it loads, so
//! the build refuses a file outside it before any analysis, as a package manager refuses a bad layout before it builds.

use mago_analyzer::code::IssueCode;
use mago_database::DatabaseReader;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::Position;
use mago_span::Span;

const WEB_ENTRY_FILE: &str = "app/Web.sharp";

/// The `project-shape` error of each PHP# file of the project in `database` that is outside `app/` and `tests/`, in the
/// order of their paths. A file under `vendor/` is a package's, never the project's, and one under `.sharp/` is the compiled
/// folder's, which holds the program `sharp database update` generates for its run.
/// `autoload` holds what `composer.json`'s autoload names: a refused file its classmap or files list
/// names gets that entry's edit beside its move, since `composer dump-autoload` fails on an entry naming a moved file.
/// Each error comes with the fixes `sharp format` applies for it, none when only a person can make the change.
pub(crate) fn files_outside_the_shape(
    database: &impl DatabaseReader,
    autoload: &Autoload,
) -> Vec<(Issue, Vec<ShapeFix>)> {
    let mut outside: Vec<_> = database
        .files()
        .filter(|file| file.is_application)
        .map(|file| (String::from_utf8_lossy(&file.name).into_owned(), file))
        .filter(|(name, _)| {
            !["app/", "tests/", "checks/", "vendor/", ".sharp/"].iter().any(|folder| name.starts_with(folder))
        })
        .collect();
    outside.sort_by(|(left, _), (right, _)| left.cmp(right));
    let has_web_entry_file = database.files().any(|file| file.name.as_ref() == WEB_ENTRY_FILE.as_bytes());

    outside
        .iter()
        .map(|(name, file)| {
            let (message, fixes) = match web_entry_class(file.contents()) {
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
    let sharp_toml = held_sharp_toml.clone();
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
