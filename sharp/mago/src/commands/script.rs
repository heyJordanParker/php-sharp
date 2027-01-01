//! What a project's pages take from JavaScript: the classes `sharp` writes for it, and the page's files it packs.
//! `sharp/runtime/browser/pack.mjs` does both, with the TypeScript and the Vite that stand beside the project's npm
//! packages.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use mago_database::Database;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_database::markup::script_tags;
use mago_database::script::ENDINGS;
use mago_database::script::Given;
use mago_database::script::Scripts;
use mago_packages::npm::FOLDER;
use serde_json::Value;
use serde_json::json;
use sha2::Digest;
use sha2::Sha256;

use super::packages::npm_of;

const PACK: &str = include_str!("../../../runtime/browser/pack.mjs");
const PAGE: &str = include_str!("../../../runtime/browser/page.js");
const PACKAGES: &str = include_str!("../../../runtime/browser/packages.js");

/// Where `sharp` keeps what it writes for the packages, from the project's folder.
const WORK: &str = ".sharp";

/// Where the classes of the packages stand, as the files of the app do.
const CLASSES: &str = "app/.packages";

/// What the imports of the project in `workspace` can name that is JavaScript.
pub fn scripts(workspace: &Path) -> Result<Scripts, String> {
    let npm = npm_of(workspace)?;
    let mut files = Vec::new();
    let mut folders = vec![workspace.join("app")];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.is_dir() {
                folders.push(path);
            } else if ENDINGS.iter().any(|ending| path.to_string_lossy().ends_with(ending))
                && let Ok(own) = path.strip_prefix(workspace)
            {
                files.push(own.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"));
            }
        }
    }
    files.sort_unstable();

    Ok(Scripts::new(npm.dependencies.keys().map(String::as_str), files.into_iter()))
}

/// Adds the class of each use the app makes of JavaScript to `database`, and gives what [`pack`] packs for them, or none
/// where it uses nothing.
pub fn declare(workspace: &Path, database: &mut Database<'_>, scripts: &Scripts) -> Result<Option<Value>, String> {
    if scripts.is_empty() {
        return Ok(None);
    }
    let (mut tags, mut called) = (Vec::new(), Vec::new());
    for file in database.files().filter(|file| file.name.starts_with(b"app/")) {
        let name = String::from_utf8_lossy(&file.name).into_owned();
        if name.ends_with(".sharphtml") {
            for tag in script_tags(file.contents(), scripts) {
                let given: Vec<Value> = tag
                    .given
                    .iter()
                    .map(|(name, given)| match given {
                        Given::Text(text) => json!([name, "text", text]),
                        Given::Flag => json!([name, "flag"]),
                        Given::Value => json!([name, "value"]),
                        Given::Function(count, false) => json!([name, "function", count]),
                        Given::Function(count, true) => json!([name, "waits", count]),
                        Given::Bound => json!([name, "bound"]),
                        Given::Html => json!([name, "html"]),
                    })
                    .collect();
                tags.push(
                    json!({ "import": tag.import, "class": tag.class, "given": given, "at": tag.at, "file": name }),
                );
            }
        }
        for one in scripts.called(file.contents()) {
            called.push(json!({ "import": one.import, "members": one.members, "file": name }));
        }
    }
    if tags.is_empty() && called.is_empty() {
        return Ok(None);
    }
    let sources: Vec<Value> =
        scripts.sources().map(|(name, source)| json!([String::from_utf8_lossy(name), source])).collect();
    let mut input = json!({ "sources": sources, "tags": tags, "called": called });
    // The types are read again only where what they are read from changed.
    let mut read = Sha256::new();
    read.update(PACK.as_bytes());
    read.update(input.to_string().as_bytes());
    for path in scripts.sources().map(|(_, source)| source).chain(["sharp.lock"]) {
        read.update(std::fs::read(workspace.join(path)).unwrap_or_default());
    }
    input["read"] = json!(read.finalize().iter().map(|byte| format!("{byte:02x}")).collect::<String>());
    let kept = workspace.join(FOLDER).join(WORK).join("declare.answer.json");
    let kept = std::fs::read(kept).ok().and_then(|text| serde_json::from_slice::<Value>(&text).ok());
    let found = match kept.filter(|kept| kept["read"] == input["read"]) {
        Some(kept) => kept,
        None => ask(workspace, "declare", input)?,
    };
    let errors: Vec<String> =
        found["errors"].as_array().into_iter().flatten().map(|error| told(database, error)).collect();
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    let files: BTreeMap<String, String> = serde_json::from_value(found["files"].clone()).unwrap_or_default();
    for (name, text) in files {
        let name = format!("{CLASSES}/{name}").into_bytes();
        database.add(File::new(Cow::Owned(name), FileType::Host, None, Cow::Owned(text.into_bytes())));
    }

    Ok(Some(found))
}

/// What is wrong with a use, with its place.
fn told(database: &Database<'_>, error: &Value) -> String {
    let (name, at) = (error["file"].as_str().unwrap_or_default(), error["at"].as_u64().unwrap_or_default() as u32);
    let message = error["message"].as_str().unwrap_or_default();
    let line = database.files().find(|file| file.name.as_ref() == name.as_bytes()).map(|file| file.line_number(at) + 1);

    format!("{name}:{}: {message}", line.unwrap_or(1))
}

/// Writes the files a page of the project loads beside `program`, its WebAssembly module, with what `found` says they
/// use.
pub fn pack(workspace: &Path, program: &Path, found: Option<&Value>) -> Result<(), String> {
    let out = program.parent().unwrap_or(workspace);
    let Some(found) = found else {
        let app = "import { open } from './page.js'\n\nopen('/_app/app.wasm')\n";
        for (name, text) in [("page.js", PAGE), ("app.js", app)] {
            let path = out.join(name);
            std::fs::write(&path, text).map_err(|error| format!("sharp can't write {}: {error}.", path.display()))?;
        }

        return Ok(());
    };
    let input = json!({ "found": found, "out": out, "program": "/_app/app.wasm" });

    ask(workspace, "bundle", input).map(|_| ())
}

/// What `pack.mjs` answers.
fn ask(workspace: &Path, command: &str, mut input: Value) -> Result<Value, String> {
    let work = workspace.join(FOLDER).join(WORK);
    let failed = |path: &PathBuf, error: std::io::Error| format!("sharp can't write {}: {error}.", path.display());
    std::fs::create_dir_all(&work).map_err(|error| failed(&work, error))?;
    let answer = work.join(format!("{command}.answer.json"));
    input["project"] = json!(workspace);
    input["runtime"] = json!(work);
    input["answer"] = json!(answer);
    let asked = format!("{command}.json");
    for (name, text) in
        [("pack.mjs", PACK), ("page.js", PAGE), ("packages.js", PACKAGES), (asked.as_str(), &input.to_string())]
    {
        let path = work.join(name);
        std::fs::write(&path, text).map_err(|error| failed(&path, error))?;
    }
    let script = format!("{WORK}/pack.mjs");
    npm_of(workspace)?
        .run(workspace, &script, &[command, &format!("{WORK}/{asked}")])
        .map_err(|error| error.to_string())?;
    let text = std::fs::read(&answer).map_err(|error| format!("sharp can't read {}: {error}.", answer.display()))?;

    serde_json::from_slice(&text).map_err(|error| format!("sharp can't read {}: {error}.", answer.display()))
}
