//! The program of a web project's pages, which runs in the browser: `public/build/app.wasm`, and the `page.js` that
//! starts it. It holds each view that does something in the browser and the code those views name. A project with no such
//! view gets neither, and its pages load nothing.
//!
//! The program is a project of its own in [`FOLDER`]: each view as the class that draws it in the browser, a copy of each
//! class the views name, and [`PROGRAM`], which page.js calls. `sharp` compiles it as it compiles any program.

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use mago_database::markup;
use mago_database::process;
use sha2::Digest;
use sha2::Sha256;

use crate::commands::prerender;

/// The program's own project.
pub const FOLDER: &str = ".sharp/browser";

/// The class page.js calls.
const PROGRAM: &str = "app/BrowserTab.sharp";

const MODULE: &str = "public/build/app.wasm";
const SCRIPT: &str = "public/build/page.js";

/// What the last program was compiled from.
const KEY: &str = ".sharp/browser.key";

const DRAW: &str = include_str!("../../templates/browser/draw.js");
const PAGE: &str = include_str!("../../templates/browser/page.js");

/// A class of the project: its namespace and its name, and its text as the browser's program has it.
struct Class {
    namespace: String,
    name: String,
    text: String,
    /// The view's full name, where the browser can start at it.
    starts: Option<String>,
}

impl Class {
    fn full_name(&self) -> String {
        if self.namespace.is_empty() { self.name.clone() } else { format!("{}.{}", self.namespace, self.name) }
    }
}

/// Compiles the program of the project in `root`, when a view needs one and something it is made of changed. `runtime`
/// gives the runtime's bitcode for WebAssembly.
///
/// # Errors
///
/// Returns what to tell the developer when the program can't be compiled.
pub fn compile(root: &Path, runtime: impl FnOnce() -> Result<PathBuf, String>) -> Result<(), String> {
    let mut classes = BTreeMap::new();
    let app = root.join("app");
    if !app.is_dir() || root.ends_with(prerender::FOLDER) {
        return Ok(());
    }
    let namespace = namespace(root)?;
    read(&app, &app, &namespace, &mut classes).map_err(|error| format!("error: app/ can't be read: {error}."))?;
    let parts = parts(&classes);
    if parts.is_empty() {
        for written in [MODULE, SCRIPT, KEY] {
            std::fs::remove_file(root.join(written)).ok();
        }

        return Ok(());
    }

    let mut files: BTreeMap<PathBuf, String> =
        parts.iter().map(|path| (Path::new("app").join(path), classes[*path].text.clone())).collect();
    files.insert(PROGRAM.into(), program(&namespace, parts.iter().filter_map(|path| classes[*path].starts.as_deref())));
    files.insert("app/Module.sharp".into(), module(&namespace));
    files.insert(
        mago_database::project::FILE.into(),
        format!(
            "[workspace]\nname = \"app/browser\"\nversion = \"0.1.0\"\nnamespace = \"{namespace}\"\n\n[dependencies]\n"
        ),
    );
    let key = key(&files);
    let kept = root.join(KEY);
    if root.join(MODULE).is_file()
        && root.join(SCRIPT).is_file()
        && std::fs::read_to_string(&kept).is_ok_and(|last| last == key)
    {
        return Ok(());
    }

    let runtime = runtime()?;
    let folder = root.join(FOLDER);
    write(&folder, &files).map_err(|error| format!("error: {FOLDER} can't be written: {error}."))?;
    let written = folder.join("app.wasm");
    sharp(
        &folder,
        &[
            "debug",
            "native",
            &written.to_string_lossy(),
            "--wasm",
            "--program",
            PROGRAM,
            "--runtime",
            &runtime.to_string_lossy(),
        ],
    )?;

    let start = std::fs::read_to_string(written.with_extension("js"))
        .map_err(|error| format!("error: {FOLDER}/app.js can't be read: {error}."))?;
    let script = [start.replace("\nexport ", "\n"), DRAW.to_owned(), PAGE.to_owned()].map(|part| bare(&part)).concat();
    root.join(SCRIPT)
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(root.join(SCRIPT), script))
        .and_then(|()| std::fs::rename(&written, root.join(MODULE)))
        .and_then(|()| std::fs::write(&kept, key))
        .map_err(|error| format!("error: public/build can't be written: {error}."))
}

/// The namespace `sharp.toml` gives the folder `app/`, or the one `composer.json` does in a project without it.
pub(super) fn namespace(root: &Path) -> Result<String, String> {
    let settings = mago_database::workspace::settings(root)
        .map_err(|error| format!("error: {}: {error}", mago_database::project::FILE))?;
    let named = settings.as_ref().and_then(|settings| {
        settings.table.get("workspace").and_then(|workspace| workspace.get("namespace")).and_then(toml::Value::as_str)
    });

    if let Some(named) = named {
        return Ok(named.to_owned());
    }
    let listed = std::fs::read(root.join("composer.json")).ok();
    let listed = listed.and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok()).unwrap_or_default();
    let folders = listed.pointer("/autoload/psr-4").and_then(serde_json::Value::as_object);
    let named = folders.into_iter().flatten().find_map(|(prefix, folder)| {
        let holds =
            |folder: &serde_json::Value| folder.as_str().is_some_and(|folder| folder.trim_matches('/') == "app");

        (holds(folder) || folder.as_array().is_some_and(|folders| folders.iter().any(holds))).then_some(prefix)
    });

    Ok(named.map_or_else(String::new, |prefix| prefix.trim_end_matches('\\').replace('\\', ".")))
}

/// Reads each class under `folder`, by the path its file has in the program.
fn read(app: &Path, folder: &Path, namespace: &str, classes: &mut BTreeMap<PathBuf, Class>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        if path.is_dir() {
            let inner = if namespace.is_empty() { name } else { format!("{namespace}.{name}") };
            read(app, &path, &inner, classes)?;
            continue;
        }
        let file_name = path.file_name().unwrap_or_default().to_string_lossy();
        let (text, starts) = if markup::is_markup_name(file_name.as_bytes()) {
            let held = Some(namespace).filter(|namespace| !namespace.is_empty());
            let lowered = markup::lower_for_browser(&std::fs::read(&path)?, &name, held);
            let starts = lowered.island.filter(|island| island.starts).map(|island| island.view);

            (String::from_utf8_lossy(&lowered.text).into_owned(), starts)
        } else if markup::is_sharp_name(file_name.as_bytes()) && name != "Module" {
            (std::fs::read_to_string(&path)?, None)
        } else {
            continue;
        };
        let inside = path.strip_prefix(app).unwrap_or(&path).with_extension("sharp");
        classes.insert(inside, Class { namespace: namespace.to_owned(), name, text, starts });
    }

    Ok(())
}

/// The files of the views the browser starts at, and of each class they name, and so on.
fn parts(classes: &BTreeMap<PathBuf, Class>) -> Vec<&PathBuf> {
    let mut parts: Vec<&PathBuf> =
        classes.iter().filter(|(_, class)| class.starts.is_some()).map(|(path, _)| path).collect();
    let mut at = 0;
    while at < parts.len() {
        let class = &classes[parts[at]];
        for (path, other) in classes {
            let beside =
                class.namespace == other.namespace || class.namespace.starts_with(&format!("{}.", other.namespace));
            let named = names(&class.text, &other.full_name()) || (beside && names(&class.text, &other.name));
            if named && !parts.contains(&path) {
                parts.push(path);
            }
        }
        at += 1;
    }
    parts.sort_unstable();

    parts
}

/// Whether `text` writes `name` with no part of another name beside it.
fn names(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| {
        let part = |character: char| character.is_alphanumeric() || character == '_';

        !text[..at].ends_with(|character: char| part(character) || character == '.')
            && !text[at + name.len()..].starts_with(part)
    })
}

/// The class page.js calls, which makes a view from what the server gave it.
fn program<'class>(namespace: &str, views: impl Iterator<Item = &'class str>) -> String {
    let views: Vec<&str> = views.collect();
    let imports: String =
        views.iter().enumerate().map(|(place, view)| format!("import {view} as View{place};\n")).collect();
    let entries: String = views
        .iter()
        .enumerate()
        .map(|(place, view)| {
            let takes = "(PagePart scope, string island, List<string> props)";

            format!("        \"{view}\": {takes} => View{place}.from(island, props).draw(scope),\n")
        })
        .collect();
    let named = if namespace.is_empty() { String::new() } else { format!("namespace {namespace};\n\n") };

    format!(
        r#"{named}{imports}import Sharp.Interop.Export;
import Sharp.Web.Client;
import Sharp.Web.PagePart;

public class BrowserTab
{{
    private static Client? client = null;

    public BrowserTab(private Client opened) {{}}

    public void main()
    {{
        BrowserTab.client = this.opened;
    }}

    [Export("start")]
    public static string start(string island, string view, string props)
    {{
        const draw = BrowserTab.views().get(view) ?? throw new ArgumentException(`The page has no view ${{view}}.`);
        const lines = props.split("\n");

        return BrowserTab.tab().start(island, (PagePart scope) => draw(scope, island, lines));
    }}

    [Export("stop")]
    public static string stop(string island) => BrowserTab.tab().stop(island);

    [Export("happened")]
    public static string happened(int element, string name, string value, bool checked, string key) =>
        BrowserTab.tab().happened(element, name, value, checked, key);

    [Export("answered")]
    public static string answered(int request, int status, string body) =>
        BrowserTab.tab().answered(request, status, body);

    [Export("received")]
    public static string received(int socket, string message) => BrowserTab.tab().received(socket, message);

    [Export("rang")]
    public static string rang(int timer) => BrowserTab.tab().rang(timer);

    [Export("turn")]
    public static string turn() => BrowserTab.tab().turn();

    private static Map<string, Function<void(PagePart, string, List<string>) uses Clock, Console, Dom, Random>> views() => [
{entries}    ];

    private static Client tab() => BrowserTab.client ?? throw new InvalidOperationException("The page is not open.");
}}
"#
    )
}

/// What the program of a page runs on: the browser.
fn module(namespace: &str) -> String {
    let named = if namespace.is_empty() { String::new() } else { format!("namespace {namespace};\n\n") };

    format!(
        "{named}import Sharp.Web.Client;\nimport Sharp.Web.Page;\nimport Sharp.Web.PageDom;\n\nmodule\n{{\n    \
         singleton Page() = new Page();\n    singleton PageDom(Page page) = new PageDom(page);\n    \
         singleton Client(Page page, PageDom dom) = new Client(page, dom);\n}}\n"
    )
}

/// Writes `files` into `folder`, and removes each other file of an earlier program.
pub(super) fn write(folder: &Path, files: &BTreeMap<PathBuf, String>) -> std::io::Result<()> {
    let app = folder.join("app");
    if app.is_dir() {
        std::fs::remove_dir_all(&app)?;
    }
    for (path, text) in files {
        let target = folder.join(path);
        target.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        std::fs::write(&target, text)?;
    }

    Ok(())
}

/// Runs this `sharp` on the project in `folder`, which a build made.
pub(super) fn sharp(folder: &Path, arguments: &[&str]) -> Result<(), String> {
    let output = std::env::current_exe()
        .and_then(|sharp| {
            process::output(
                Command::new(sharp)
                    .args(["--no-version-check", "--colors", "never"])
                    .args(arguments)
                    .current_dir(folder),
            )
        })
        .map_err(|error| format!("error: sharp can't start for {}: {error}.", folder.display()))?;
    if output.status.success() {
        return Ok(());
    }
    let said = [output.stdout, output.stderr].concat();
    let said = String::from_utf8_lossy(&said);
    let said: Vec<&str> = said.lines().filter(|line| !line.trim_start().starts_with("INFO")).collect();

    Err(format!("error: {} can't be compiled:\n{}", folder.display(), said.join("\n").trim()))
}

/// The script without what only its readers need: its comments and the spaces its lines start with.
fn bare(script: &str) -> String {
    let mut inside = false;
    let mut bare = String::new();
    for line in script.lines().map(str::trim) {
        if inside || line.starts_with("/*") {
            inside = !line.ends_with("*/");
            continue;
        }
        if !line.is_empty() && !line.starts_with("//") {
            bare.push_str(line);
            bare.push('\n');
        }
    }

    bare
}

/// The digest of everything the program is made of, `sharp` included.
pub(super) fn key(files: &BTreeMap<PathBuf, String>) -> String {
    let mut digest = Sha256::new();
    digest.update(crate::consts::BUILD_ID);
    digest.update(DRAW);
    digest.update(PAGE);
    for (path, text) in files {
        digest.update(path.as_os_str().as_encoded_bytes());
        digest.update([0]);
        digest.update(text);
        digest.update([0]);
    }

    digest.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}
