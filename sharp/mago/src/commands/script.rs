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
use mago_database::script::CLASSES;
use mago_database::script::ENDINGS;
use mago_database::script::Given;
use mago_database::script::Scripts;
use mago_native::llvm::Pages;
use mago_orchestrator::OrchestratorError;
use mago_orchestrator::Refused;
use mago_packages::npm::FOLDER;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_sharp_bridge::unit::COMPILED_FOLDER;
use mago_span::Position;
use mago_span::Span;
use rayon::prelude::*;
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

/// The app's style sheet, which each of its pages loads.
const STYLE: &str = "app/Web.css";

/// The tags each page's head ends with.
const HEAD: &str = ".head";

/// A line for each page: its name, its own modules in the order they start, and the tags that load the components of
/// JavaScript's it shows, with a tab between each two.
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
pub fn prepare(workspace: &Path, database: &mut Database<'_>) -> Result<(), OrchestratorError> {
    if !database
        .files()
        .any(|file| !file.is_standard_library && is_markup_name(&file.name) && is_drawn(file.contents()))
    {
        return Ok(());
    }
    let scripts = scripts(workspace).map_err(OrchestratorError::General)?;
    declare(workspace, database, &scripts)?;
    database.draw_pages(Side::Server, &scripts);

    Ok(())
}

/// Adds the class of each use the app makes of JavaScript to `database`, and gives what [`pack`] packs for them, or none
/// where it uses nothing.
pub fn declare(
    workspace: &Path,
    database: &mut Database<'_>,
    scripts: &Scripts,
) -> Result<Option<Value>, OrchestratorError> {
    if scripts.is_empty() {
        return Ok(None);
    }
    let (mut tags, mut called) = (Vec::new(), Vec::new());
    for file in database.files().filter(|file| file.name.starts_with(b"app/")) {
        let name = String::from_utf8_lossy(&file.name).into_owned();
        if name.ends_with(".sharphtml") {
            for tag in file.script_tags(scripts) {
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
            let members: Vec<Value> =
                one.members.iter().map(|member| json!([member.name, member.at, member.given])).collect();
            called.push(json!({ "import": one.import, "members": members, "file": name }));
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
    // What is read names the project's files by their whole paths.
    read.update(workspace.as_os_str().as_encoded_bytes());
    read.update(input.to_string().as_bytes());
    for path in scripts.sources().map(|(_, source)| source).chain(["sharp.lock"]) {
        read.update(std::fs::read(workspace.join(path)).unwrap_or_default());
    }
    input["read"] = json!(read.finalize().iter().map(|byte| format!("{byte:02x}")).collect::<String>());
    let kept = workspace.join(FOLDER).join(WORK).join("declare.answer.json");
    let kept = std::fs::read(kept).ok().and_then(|text| serde_json::from_slice::<Value>(&text).ok());
    let found = match kept.filter(|kept| kept["read"] == input["read"]) {
        Some(kept) => kept,
        None => ask(workspace, "declare", input).map_err(OrchestratorError::General)?,
    };
    let issues: IssueCollection =
        found["errors"].as_array().into_iter().flatten().map(|error| mistake(database, error)).collect();
    if !issues.is_empty() {
        return Err(OrchestratorError::Refused(Box::new(Refused { database: database.read_only(), issues })));
    }
    let files: BTreeMap<String, String> = serde_json::from_value(found["files"].clone()).unwrap_or_default();
    for (name, text) in files {
        let name = format!("{CLASSES}/{name}").into_bytes();
        database.add(File::new(Cow::Owned(name), FileType::Host, None, Cow::Owned(text.into_bytes())));
    }

    Ok(Some(found))
}

/// What is wrong with a use of JavaScript, at the name that says it.
fn mistake(database: &mut Database<'_>, error: &Value) -> Issue {
    let (name, at) = (error["file"].as_str().unwrap_or_default(), error["at"].as_u64().unwrap_or_default() as u32);
    let issue = Issue::error(error["message"].as_str().unwrap_or_default()).with_code("package-use");
    let Ok(file) = database.get_by_name(name.as_bytes()) else { return issue };
    let file = file.as_written();
    let source = file.contents();
    // A tag's place is its `<`, and what is wrong in it may be one of its attributes.
    let mut start = at as usize + usize::from(source.get(at as usize) == Some(&b'<'));
    if let Some(named) = error["name"].as_str() {
        start += source[start..].windows(named.len()).position(|word| word == named.as_bytes()).unwrap_or_default();
    }
    let written = source[start..].iter().take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
    let end = start + written.count().max(1);
    let span = Span::new(file.id, Position::new(start as u32), Position::new(end as u32));
    database.add(file);

    issue.with_annotation(Annotation::primary(span).with_message("Written here."))
}

/// How a module names what it imports of packages.js: each name after its length.
const REACHES: [&[u8]; 2] = [b"\x05sharp\x05reach", b"\x05sharp\x04hear"];

/// What [`pack`] packs beside the pages' modules.
pub struct Packed<'build> {
    /// What the app uses of JavaScript, as [`declare`] found it.
    pub found: Option<&'build Value>,
    /// The name of each page, in the order the modules number them.
    pub pages: &'build [String],
    /// The files of the views each page shows, by its name.
    pub shown: &'build BTreeMap<String, Vec<String>>,
}

/// Writes the files the project's pages load into `out`, each named after what it holds and compressed beside itself:
/// the modules of `pages`, their script with what the app uses of JavaScript, and their style sheet. `.head` holds the
/// tags that load what every page does, which the server writes at the end of each page's head, and `.loads` what each
/// page loads alone.
pub fn pack(workspace: &Path, out: &Path, pages: &Pages, asked: &Packed<'_>) -> Result<(), String> {
    let failed = |path: &Path, error: std::io::Error| format!("sharp can't write {}: {error}.", path.display());
    let kept = workspace.join(COMPILED_FOLDER).join("native").join("packed.kept");
    let key = packed_from(workspace, pages, asked);
    if out.join(HEAD).is_file() && std::fs::read_to_string(&kept).is_ok_and(|held| held == key) {
        return Ok(());
    }
    // What an earlier build packed is no longer whole from here on.
    std::fs::remove_file(&kept).ok();
    let mut files = Vec::new();
    let mut keep = |kind: &str, ending: &str, text: &[u8]| {
        let hash: String = Sha256::digest(text).iter().take(5).map(|byte| format!("{byte:02x}")).collect();
        let name = format!("{kind}-{hash}.{ending}");
        let path = out.join(&name);
        std::fs::write(&path, text).map_err(|error| failed(&path, error))?;
        files.push(name.clone());

        Ok::<_, String>(name)
    };
    std::fs::create_dir_all(out).map_err(|error| failed(out, error))?;
    let program = keep("app", "wasm", &pages.program)?;
    let mut parts: Vec<Vec<String>> = vec![Vec::new(); asked.pages.len()];
    for part in &pages.parts {
        let name = keep("page", "wasm", &part.module)?;
        for page in &part.pages {
            parts[*page].push(name.clone());
        }
    }
    // A page that reads or calls a value of JavaScript's takes what does that, whether or not the app lists a package.
    let reaches = std::iter::once(&pages.program)
        .chain(pages.parts.iter().map(|part| &part.module))
        .any(|module| REACHES.iter().any(|import| module.windows(import.len()).any(|word| word == *import)));
    let mut links: BTreeMap<&str, String> = BTreeMap::new();
    if npm_of(workspace)?.dependencies.is_empty() {
        let opens = if reaches {
            let packages = bare(PACKAGES).replacen("export const", "const", 1);

            format!(
                "const packages = (() => {{\n{packages}\nreturn packages\n}})()\nopen({{ packages: packages({{}}) }})\n"
            )
        } else {
            "open()\n".to_owned()
        };
        keep("app", "js", format!("{}\n{opens}", bare(PAGE)).as_bytes())?;
        if let Ok(style) = std::fs::read(workspace.join(STYLE)) {
            keep("app", "css", &style)?;
        }
    } else {
        // Of what the app uses, only which modules and components it is says what is packed, and not where.
        let used = |name: &str| asked.found.map_or(&Value::Null, |found| &found[name]).clone();
        let found = json!({ "components": used("components"), "modules": used("modules") });
        let input = json!({ "found": found, "out": out, "pages": asked.shown, "reaches": reaches });
        let styled = workspace.join(STYLE).is_file();
        let (bundled, style) = std::thread::scope(|threads| {
            let style =
                styled.then(|| threads.spawn(|| ask(workspace, "style", json!({ "out": out, "style": STYLE }))));
            let bundled = bundled(workspace, out, input);
            let style =
                style.map(|style| style.join().unwrap_or_else(|_| Err("The style sheet's pack panicked.".into())));

            (bundled, style.transpose())
        });
        let (bundled, style) = (bundled?, style?.unwrap_or_default());
        for made in [&style, &bundled] {
            files.extend(made["files"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned));
        }
        for page in asked.pages {
            let held = bundled["loads"][page].as_array().into_iter().flatten().filter_map(Value::as_str);
            let tags = held.map(|file| format!("<link rel=\"modulepreload\" href=\"/_app/{file}\">"));
            links.insert(page, tags.collect());
        }
    }
    let mut loads = String::new();
    for (page, parts) in asked.pages.iter().zip(&parts) {
        let parts: Vec<String> = parts.iter().map(|part| format!("/_app/{part}")).collect();
        let links = links.get(page.as_str()).map(String::as_str).unwrap_or_default();
        loads.push_str(&format!("{page}\t{}\t{links}\n", parts.join(" ")));
    }
    // A file's name says what it holds, so one an earlier build compressed is compressed already.
    type Compress = fn(&[u8]) -> Vec<u8>;
    let compressed = files.iter().filter(|name| PACKED.iter().any(|ending| name.ends_with(ending)));
    let compressed = compressed.flat_map(|name| {
        let whole = out.join(name);

        [(".br", brotli as Compress), (".gz", gzip)]
            .map(|(ending, pack)| (whole.clone(), out.join(format!("{name}{ending}")), pack))
    });
    let compressed: Vec<_> = compressed.filter(|(_, path, _)| !path.is_file()).collect();
    compressed.par_iter().try_for_each(|(whole, path, pack)| {
        let text = std::fs::read(whole).map_err(|error| failed(whole, error))?;
        // A build that ends here leaves no half a file under the name.
        let half = PathBuf::from(format!("{}.half", path.display()));
        std::fs::write(&half, pack(&text))
            .and_then(|()| std::fs::rename(&half, path))
            .map_err(|error| failed(path, error))
    })?;
    // What a component brings comes after the app's own sheet, as it does in the script that imports it.
    let styles = files.iter().filter(|name| name.ends_with(".css"));
    let style: String = styles.map(|name| format!("<link rel=\"stylesheet\" href=\"/_app/{name}\">")).collect();
    let script = files.iter().find(|name| name.starts_with("app-") && name.ends_with(".js"));
    let script = script.map(String::as_str).unwrap_or_default();
    let head =
        format!("{style}<script type=\"module\" src=\"/_app/{script}\" data-program=\"/_app/{program}\"></script>");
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

    std::fs::create_dir_all(kept.parent().unwrap_or(workspace))
        .and_then(|()| std::fs::write(&kept, key))
        .map_err(|error| failed(&kept, error))
}

/// What `pack.mjs` packs of the page's script, or what it packed before where all it reads is as it was: the packages,
/// and every file of the app that holds no PHP#, as a component imports any of them.
fn bundled(workspace: &Path, out: &Path, mut input: Value) -> Result<Value, String> {
    let mut hash = Sha256::new();
    for text in [PACK, PAGE, PACKAGES, &input.to_string()] {
        hash.update(text.len().to_le_bytes());
        hash.update(text);
    }
    for (name, text) in own_files(workspace, |name| !name.ends_with(".sharp") && !name.ends_with(".sharphtml")) {
        hash.update([name.len().to_le_bytes(), text.len().to_le_bytes()].concat());
        hash.update(name);
        hash.update(text);
    }
    let read: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    let kept = std::fs::read(workspace.join(FOLDER).join(WORK).join("bundle.answer.json"));
    let kept = kept.ok().and_then(|text| serde_json::from_slice::<Value>(&text).ok());
    let whole = |kept: &Value| {
        let mut files = kept["files"].as_array().into_iter().flatten().filter_map(Value::as_str);

        kept["read"] == *read && files.all(|file| out.join(file).is_file())
    };
    if let Some(kept) = kept.filter(whole) {
        return Ok(kept);
    }
    input["read"] = json!(read);

    ask(workspace, "bundle", input)
}

/// Each file of the project's own that `wanted` takes by its name, with its path and what it holds.
fn own_files(workspace: &Path, wanted: impl Fn(&str) -> bool) -> Vec<(Vec<u8>, Vec<u8>)> {
    let (mut found, mut folders) = (Vec::new(), vec![workspace.to_path_buf()]);
    while let Some(folder) = folders.pop() {
        let entries = std::fs::read_dir(&folder).into_iter().flatten().flatten();
        for path in entries.map(|entry| entry.path()) {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let built = folder == workspace && ["bin", "public", "vendor", "node_modules"].contains(&name.as_str());
            if built || name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else if wanted(&name)
                && let Ok(text) = std::fs::read(&path)
            {
                found.push((path.as_os_str().as_encoded_bytes().to_vec(), text));
            }
        }
    }
    found.sort_unstable();

    found
}

/// A hash of all [`pack`] writes the pages' files from: the modules, what the app uses of JavaScript, its packages, and
/// every file of the project's own, since a style sheet may hold the classes any of them names.
fn packed_from(workspace: &Path, pages: &Pages, asked: &Packed<'_>) -> String {
    let mut hash = Sha256::new();
    let mut add = |text: &[u8]| {
        hash.update(text.len().to_le_bytes());
        hash.update(text);
    };
    [PACK, PAGE, PACKAGES].iter().for_each(|script| add(script.as_bytes()));
    add(&pages.program);
    for part in &pages.parts {
        add(&part.module);
        add(format!("{:?}", part.pages).as_bytes());
    }
    add(format!("{:?} {:?} {:?}", asked.found, asked.pages, asked.shown).as_bytes());
    for (name, text) in own_files(workspace, |_| true) {
        add(&name);
        add(&text);
    }

    hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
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
        // Another ask of the same build may read it now, so it is whole at every moment.
        let written = work.join(format!("{name}.{command}"));
        std::fs::write(&written, text)
            .and_then(|()| std::fs::rename(&written, &path))
            .map_err(|error| failed(&path, error))?;
    }
    let script = format!("{WORK}/pack.mjs");
    npm_of(workspace)?
        .run(workspace, &script, &[command, &format!("{WORK}/{asked}")])
        .map_err(|error| error.to_string())?;
    let text = std::fs::read(&answer).map_err(|error| format!("sharp can't read {}: {error}.", answer.display()))?;

    serde_json::from_slice(&text).map_err(|error| format!("sharp can't read {}: {error}.", answer.display()))
}
