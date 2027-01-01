//! `sharp add component` and `sharp add icon`: shadcn's components and Lucide's icons, written in PHP#, as files of the
//! app that its developer changes like any other.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;

use crate::commands::browser;

/// Where the app keeps its components.
const FOLDER: &str = "app/Components";

/// The namespace the files of the install are written in.
const NAMESPACE: &str = "namespace App.Components;";

/// The class that joins the classes of Tailwind, which the components read.
const CLASSES: &str = "Classes.sharp";

/// The stylesheet with the theme's colors.
const STYLES: &str = "Web.css";

/// Writes the components of the names into the app, with those they show, and the theme where the app has no stylesheet.
///
/// # Errors
///
/// With what `sharp` prints when there is no such component, or a file can't be written.
pub fn add(workspace: &Path, names: &[String]) -> Result<(), String> {
    let source = browser::install()?.join("components");
    let groups = groups(&source)?;
    let listed = groups.keys().cloned().collect::<Vec<_>>().join(", ");
    if names.is_empty() {
        return Err(format!("name a component, as `sharp add component button`. There are {listed}."));
    }
    let owners: BTreeMap<&str, &str> =
        groups.iter().flat_map(|(group, parts)| parts.keys().map(|part| (part.as_str(), group.as_str()))).collect();
    let mut wanted = BTreeSet::new();
    let mut next: Vec<&str> = names.iter().map(String::as_str).collect();
    while let Some(name) = next.pop() {
        let parts = groups.get(name).ok_or_else(|| format!("there is no component `{name}`. There are {listed}."))?;
        if wanted.insert(name) {
            next.extend(parts.values().flat_map(|view| shown(view)).filter_map(|part| owners.get(part).copied()));
        }
    }

    let folder = workspace.join(FOLDER);
    let read = |name: &str| {
        let path = source.join(name);

        std::fs::read_to_string(&path).map_err(|error| format!("sharp can't read {}: {error}.", path.display()))
    };
    let namespace = namespace(workspace)?;
    let classes = read(CLASSES)?.replacen(NAMESPACE, &format!("namespace {namespace}.Components;"), 1);
    put(&folder.join(CLASSES), &classes)?;
    for name in wanted {
        let mut kept = Vec::new();
        for (part, view) in &groups[name] {
            if !put(&folder.join(format!("{part}.sharphtml")), view)? {
                kept.push(format!("{part}.sharphtml"));
            }
        }
        let parts = groups[name].keys().cloned().collect::<Vec<_>>().join(", ");
        println!("Added {name} to {FOLDER}: {parts}.");
        if !kept.is_empty() {
            println!("Kept what was there of {}.", kept.join(", "));
        }
    }
    let styles = workspace.join("app").join(STYLES);
    if !styles.exists() {
        put(&styles, &read(STYLES)?)?;
        println!(
            "Added app/{STYLES}. Link it in the head of your pages: <link rel=\"stylesheet\" href=\"/_sharp/app.css\">"
        );
    }

    Ok(())
}

/// Writes Lucide's icon of each name into the app, as `trash-2` in `app/Components/Icons/Trash2.sharphtml`.
///
/// # Errors
///
/// With what `sharp` prints when Lucide has no such icon, or its file can't be written.
pub fn add_icons(workspace: &Path, names: &[String]) -> Result<(), String> {
    for name in names {
        let svg = browser::icon(workspace, name)?;
        let class: String = name.split('-').map(capitalized).collect();
        let file = format!("{FOLDER}/Icons/{class}.sharphtml");
        let added = put(&workspace.join(&file), &svg)?;
        println!("{} {file}.", if added { "Added" } else { "Kept what was there of" });
    }

    Ok(())
}

fn capitalized(word: &str) -> String {
    let mut characters = word.chars();

    characters.next().map_or_else(String::new, |first| format!("{}{}", first.to_ascii_uppercase(), characters.as_str()))
}

/// The views of each component of the install, by the names of its parts.
fn groups(source: &Path) -> Result<BTreeMap<String, BTreeMap<String, String>>, String> {
    let unread = |error: std::io::Error| format!("sharp can't read {}: {error}.", source.display());
    let mut groups = BTreeMap::new();
    for folder in std::fs::read_dir(source).map_err(unread)? {
        let folder = folder.map_err(unread)?;
        if !folder.path().is_dir() {
            continue;
        }
        let mut parts = BTreeMap::new();
        for file in std::fs::read_dir(folder.path()).map_err(unread)? {
            let path = file.map_err(unread)?.path();
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            parts.insert(name, std::fs::read_to_string(&path).map_err(unread)?);
        }
        groups.insert(folder.file_name().to_string_lossy().into_owned(), parts);
    }

    Ok(groups)
}

/// The names a view shows or reads that may be components: each that starts with a capital letter after a `<` or before
/// a `.`.
fn shown(view: &str) -> impl Iterator<Item = &str> {
    view.split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|word| word.starts_with(|first: char| first.is_ascii_uppercase()))
}

/// Writes the file, and gives whether it now holds the text: one that is there with another stays.
fn put(path: &Path, text: &str) -> Result<bool, String> {
    if let Ok(held) = std::fs::read_to_string(path) {
        return Ok(held == text);
    }
    let folder = path.parent().map_or(Ok(()), std::fs::create_dir_all);

    folder
        .and_then(|()| std::fs::write(path, text))
        .map(|()| true)
        .map_err(|error| format!("sharp can't write {}: {error}.", path.display()))
}

/// The namespace of the project's `app/`.
fn namespace(workspace: &Path) -> Result<String, String> {
    let settings = mago_database::workspace::settings(workspace)?;
    let named = settings
        .as_ref()
        .and_then(|settings| settings.table.get("workspace")?.get("namespace")?.as_str().map(str::to_owned));

    Ok(named.unwrap_or_else(|| "App".to_owned()))
}
