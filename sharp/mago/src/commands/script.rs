//! What a project's pages take from JavaScript: the classes `sharp` writes for it, and the page's files it packs.
//! `sharp/runtime/browser/pack.mjs` does both, with the TypeScript and the Vite that stand beside the project's npm
//! packages.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;

use mago_database::Database;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_database::markup::Side;
use mago_database::markup::is_drawn;
use mago_database::markup::is_markup_name;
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

/// The app's style sheet, which each of its pages loads.
const STYLE: &str = "app/Web.css";

/// The tags each page's head ends with.
const HEAD: &str = ".head";

/// A line for each page that shows a component of JavaScript's: its name, and the tags that load what it shows.
const LOADS: &str = ".loads";

/// What the name of a file ends in that a browser is sent compressed.
const PACKED: [&str; 4] = [".wasm", ".js", ".css", ".svg"];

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

/// Makes each view a page shows the one the server draws, with the classes of what the app uses of JavaScript.
pub fn prepare(workspace: &Path, database: &mut Database<'_>) -> Result<(), String> {
    if !database
        .files()
        .any(|file| !file.is_standard_library && is_markup_name(&file.name) && is_drawn(file.contents()))
    {
        return Ok(());
    }
    let scripts = scripts(workspace)?;
    declare(workspace, database, &scripts)?;
    database.draw_pages(Side::Server, &scripts);

    Ok(())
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

/// Writes the files the project's pages load into `out`, each named after what it holds and compressed beside itself:
/// `program`, their WebAssembly module, their script with what `found` says they use, and their style sheet. `.head`
/// holds the tags that load them, which the server writes at the end of each page's head. `pages` names the views each
/// page shows.
pub fn pack(
    workspace: &Path,
    out: &Path,
    program: &[u8],
    found: Option<&Value>,
    pages: &BTreeMap<String, Vec<String>>,
) -> Result<(), String> {
    let failed = |path: &Path, error: std::io::Error| format!("sharp can't write {}: {error}.", path.display());
    let named = |ending: &str, text: &[u8]| {
        let hash: String = Sha256::digest(text).iter().take(5).map(|byte| format!("{byte:02x}")).collect();

        format!("app-{hash}.{ending}")
    };
    let program_name = named("wasm", program);
    let mut files = vec![program_name.clone()];
    let mut loads = String::new();
    std::fs::create_dir_all(out).map_err(|error| failed(out, error))?;
    std::fs::write(out.join(&program_name), program).map_err(|error| failed(out, error))?;
    if npm_of(workspace)?.dependencies.is_empty() {
        let script = format!("{}\nopen()\n", bare(PAGE));
        let style = std::fs::read(workspace.join(STYLE)).ok();
        for (ending, text) in [("js", Some(script.into_bytes())), ("css", style)] {
            let Some(text) = text else { continue };
            let name = named(ending, &text);
            let path = out.join(&name);
            std::fs::write(&path, text).map_err(|error| failed(&path, error))?;
            files.push(name);
        }
    } else {
        let bundled =
            ask(workspace, "bundle", json!({ "found": found.unwrap_or(&json!({})), "out": out, "pages": pages }))?;
        files.extend(bundled["files"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned));
        for (page, held) in bundled["loads"].as_object().into_iter().flatten() {
            let held = held.as_array().into_iter().flatten().filter_map(Value::as_str);
            let links = held.map(|file| format!("<link rel=\"modulepreload\" href=\"/_app/{file}\">"));
            loads.push_str(&format!("{page} {}\n", links.collect::<String>()));
        }
    }
    for name in files.iter().filter(|name| PACKED.iter().any(|ending| name.ends_with(ending))) {
        let text = std::fs::read(out.join(name)).map_err(|error| failed(&out.join(name), error))?;
        for (ending, packed) in [("br", brotli(&text)), ("gz", gzip(&text))] {
            let path = out.join(format!("{name}.{ending}"));
            std::fs::write(&path, packed).map_err(|error| failed(&path, error))?;
        }
    }
    let of = |ending: &str| files.iter().find(|name| name.starts_with("app-") && name.ends_with(ending));
    let style = of(".css").map(|name| format!("<link rel=\"stylesheet\" href=\"/_app/{name}\">")).unwrap_or_default();
    let script = of(".js").map(String::as_str).unwrap_or_default();
    let head = format!(
        "{style}<script type=\"module\" src=\"/_app/{script}\" data-program=\"/_app/{program_name}\"></script>"
    );
    for (name, text) in [(HEAD, head), (LOADS, loads)] {
        std::fs::write(out.join(name), text).map_err(|error| failed(&out.join(name), error))?;
    }
    // The folder is the build's own, so what an earlier build left in it goes.
    for entry in std::fs::read_dir(out).map_err(|error| failed(out, error))?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let whole = name.strip_suffix(".br").or_else(|| name.strip_suffix(".gz")).unwrap_or(&name);
        if ![HEAD, LOADS].contains(&name.as_str()) && !files.iter().any(|file| file == whole) && entry.path().is_file()
        {
            std::fs::remove_file(entry.path()).map_err(|error| failed(&entry.path(), error))?;
        }
    }

    Ok(())
}

/// The script without its comments and the space its lines start with. None of its texts holds a line's end.
fn bare(script: &str) -> String {
    let lines = script.lines().map(str::trim_start).filter(|line| !line.is_empty() && !line.starts_with("//"));

    lines.collect::<Vec<_>>().join("\n")
}

fn brotli(text: &[u8]) -> Vec<u8> {
    let mut packed = Vec::new();
    let settings = brotli::enc::BrotliEncoderParams { lgwin: 24, size_hint: text.len(), ..Default::default() };
    // A `Vec` takes every byte.
    let _ = brotli::BrotliCompress(&mut &*text, &mut packed, &settings);

    packed
}

fn gzip(text: &[u8]) -> Vec<u8> {
    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    let _ = packed.write_all(text);

    packed.finish().unwrap_or_default()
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
