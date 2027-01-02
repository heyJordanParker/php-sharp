//! The pages with `prerender = true`, which `sharp build` writes once: `public/build/pages/help.html` for `/help`. The
//! server sends that file, and no code of the app runs.
//!
//! The app itself says what stands at each address. A test of [`FOLDER`], a copy of the project, opens `/` and each page
//! its links lead to, until it met each such page.

use std::collections::BTreeMap;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use mago_database::markup;

use crate::commands::browser;

/// The copy of the project the test runs in.
pub const FOLDER: &str = ".sharp/prerender";

const TEST: &str = "tests/PagesTests.sharp";

/// What the test found: the HTML of each page, by its path.
const FOUND: &str = "pages.json";

/// Where the server finds the pages.
const PAGES: &str = "public/build/pages";

/// What the last pages were written from.
const KEY: &str = ".sharp/prerender.key";

/// Writes each such page of the project in `root`, when something the project is made of changed.
///
/// # Errors
///
/// Returns what to tell the developer when the app doesn't answer, or no link leads to such a page.
pub fn write(root: &Path) -> Result<(), String> {
    let app = root.join("app");
    if !app.is_dir() || root.ends_with(FOLDER) || root.ends_with(browser::FOLDER) {
        return Ok(());
    }
    let namespace = browser::namespace(root)?;
    let mut files = BTreeMap::new();
    let mut views = Vec::new();
    read(root, &app, &namespace, &mut files, &mut views)
        .map_err(|error| format!("error: app/ can't be read: {error}."))?;
    let pages = root.join(PAGES);
    let kept = root.join(KEY);
    if views.is_empty() {
        std::fs::remove_dir_all(&pages).ok();
        std::fs::remove_file(kept).ok();

        return Ok(());
    }
    for name in [mago_database::project::FILE, "sharp.lock"] {
        if let Ok(text) = std::fs::read_to_string(root.join(name)) {
            files.insert(name.into(), text);
        }
    }
    views.sort_unstable();
    files.insert(TEST.into(), test(&namespace, &views));
    let key = browser::key(&files);
    if pages.is_dir() && std::fs::read_to_string(&kept).is_ok_and(|last| last == key) {
        return Ok(());
    }

    let folder = root.join(FOLDER);
    let found = copy(root, &folder, &files)
        .map_err(|error| format!("error: {FOLDER} can't be written: {error}."))
        .and_then(|()| browser::sharp(&folder, &["test"]))
        .and_then(|()| {
            std::fs::read(folder.join(FOUND))
                .map_err(|error| format!("error: {FOLDER}/{FOUND} can't be read: {error}."))
        })?;
    let found: BTreeMap<String, [String; 2]> =
        serde_json::from_slice(&found).map_err(|error| format!("error: {FOLDER}/{FOUND} can't be read: {error}."))?;
    for (view, file) in &views {
        if !found.values().any(|[named, _]| named == view) {
            return Err(format!(
                "{}: error: `prerender = true` has `sharp build` write this page once, and no link leads to it from `/`: link to it, or delete the constant.",
                file.display()
            ));
        }
    }

    std::fs::remove_dir_all(&pages).ok();
    for (path, [_, html]) in &found {
        let file = pages.join(file_of(path)).with_extension("html");
        file.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&file, html))
            .map_err(|error| format!("error: {} can't be written: {error}.", file.display()))?;
    }

    std::fs::write(&kept, key).map_err(|error| format!("error: {KEY} can't be written: {error}."))
}

/// The file of the page at `path`, below [`PAGES`] and with no extension.
fn file_of(path: &str) -> PathBuf {
    let named: PathBuf = Path::new(path).components().filter(|part| matches!(part, Component::Normal(_))).collect();

    if named.as_os_str().is_empty() { "index".into() } else { named }
}

/// Reads each file under `folder` by its path in the project, and the full name and the path of each view that is
/// written once.
fn read(
    root: &Path,
    folder: &Path,
    namespace: &str,
    files: &mut BTreeMap<PathBuf, String>,
    views: &mut Vec<(String, PathBuf)>,
) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let full_name = if namespace.is_empty() { name.clone() } else { format!("{namespace}.{name}") };
        if path.is_dir() {
            read(root, &path, &full_name, files, views)?;
            continue;
        }
        let file_name = path.file_name().unwrap_or_default().to_string_lossy();
        let inside = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
        if markup::is_markup_name(file_name.as_bytes()) {
            let text = std::fs::read(&path)?;
            if markup::lower(&text, &name, Some(namespace)).prerender {
                views.push((full_name, inside.clone()));
            }
            files.insert(inside, String::from_utf8_lossy(&text).into_owned());
        } else if markup::is_sharp_name(file_name.as_bytes()) {
            files.insert(inside, std::fs::read_to_string(&path)?);
        }
    }

    Ok(())
}

/// Writes the copy of the project, which reads the packages of the project itself.
fn copy(root: &Path, folder: &Path, files: &BTreeMap<PathBuf, String>) -> std::io::Result<()> {
    browser::write(folder, files)?;
    std::fs::remove_file(folder.join(FOUND)).ok();
    #[cfg(unix)]
    if root.join("vendor").is_dir() && !folder.join("vendor").exists() {
        std::os::unix::fs::symlink(root.join("vendor"), folder.join("vendor"))?;
    }

    Ok(())
}

/// The test that opens the pages from `/` on, and writes what stands at each address one of `views` has.
fn test(namespace: &str, views: &[(String, PathBuf)]) -> String {
    let imports: String =
        views.iter().enumerate().map(|(place, (view, _))| format!("import {view} as View{place};\n")).collect();
    let pages: String = views
        .iter()
        .enumerate()
        .map(|(place, (view, _))| {
            format!("            \"{view}\": PagesTests.text(HttpResponse.html(new View{place}())),\n")
        })
        .collect();
    let front = if namespace.is_empty() { "Web".to_owned() } else { format!("{namespace}.Web") };

    format!(
        r##"namespace Tests;

{imports}import {front};
import Sharp.Encoding.Json;
import Sharp.IO.Files;
import Sharp.IO.SystemFiles;
import Sharp.Net.HttpResponse;
import Sharp.Net.Url;
import Sharp.Testing.Expect;
import Sharp.Testing.Test;
import Sharp.Testing.TestServer;
import Sharp.Text.Html;

module : Tests
{{
    singleton Files = SystemFiles;
}}

public class PagesTests
{{
    private TestServer<Web> server = new TestServer<Web>();

    public PagesTests(private Files files) {{}}

    [Test]
    public async void eachPageIsWritten()
    {{
        Map<string, string> views = [
{pages}        ];
        List<string> paths = ["/"];
        Set<string> met = [];
        Map<string, List<string>> found = [:];
        int at = 0;
        while (at < paths.count() && met.count() < views.count()) {{
            const path = paths[at];
            at++;
            const html = this.page(path);
            for (const [view, page] of views) {{
                if (page == html) {{
                    found[Url.decode(path)] = [view, html];
                    met.add(view);
                }}
            }}
            for (const link of PagesTests.links(html)) {{
                if (!paths.contains(link)) {{
                    paths.add(link);
                }}
            }}
        }}
        await this.files.write("{FOUND}", Json.encode(found));

        // `sharp build` says which page no link leads to.
        Expect.that(found.count() >= met.count());
    }}

    // What the app sends, or nothing where it can't answer with no data of its own.
    private string page(string path)
    {{
        try {{
            return PagesTests.text(this.server.get(path));
        }} catch (Throwable thrown) {{
            return "";
        }}
    }}

    private static string text(HttpResponse response) => response.body.toText();

    // The paths of the same site that the page links to.
    private static List<string> links(string html)
    {{
        List<string> links = [];
        for (const part of html.split(" href=\"").slice(1)) {{
            const link = Html.unescape(part.split("\"")[0]).split("#")[0].split("?")[0];
            if (link.startsWith("/") && !link.startsWith("//")) {{
                links.add(link);
            }}
        }}

        return links;
    }}
}}
"##
    )
}
