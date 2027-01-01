//! What a build writes for the browser: the program of the app's pages, the script that runs it, and the packages from
//! npm the pages use, in the app's `public/_sharp/`.

use std::ffi::OsStr;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitCode;

use clap::ColorChoice;

use mago_database::markup::first_event;
use mago_server::Server;

use crate::commands::changes::WATCH;
use crate::commands::compile::NATIVE;
use crate::commands::native;
use crate::commands::native::NativeCommand;
use crate::commands::page::RENDER_MODE;
use crate::commands::restore::Install;
use crate::config::Configuration;
use crate::error::Error;

/// Where a build writes what the browser loads, in the project's folder.
const FOLDER: &str = "public/_sharp";

/// The program that reads and packs the packages from npm, in the install's folder for the browser.
const NPM: &str = "npm/npm.ts";

/// What the script of a page ends with in an app with no package from npm.
const START: &str = "start(fetch('/_sharp/app.wasm'));\n";

/// Whether the project has a page that runs in the browser, or a view that needs one.
pub(crate) fn has_pages(root: &Path) -> bool {
    fn any(folder: &Path) -> bool {
        std::fs::read_dir(folder).into_iter().flatten().flatten().any(|entry| {
            let path = entry.path();
            if path.is_dir() {
                return any(&path);
            }

            path.extension() == Some(OsStr::new("sharphtml"))
                && std::fs::read(&path).is_ok_and(|view| view.starts_with(RENDER_MODE) || first_event(&view).is_some())
        })
    }

    any(&root.join("app"))
}

/// Installs the packages from npm that the project lists, and declares what its code uses of them, before the build
/// reads the project. The error is what `sharp` prints before it exits 1.
pub(crate) fn declare(root: &Path) -> Result<(), String> {
    let settings = mago_database::workspace::settings(root)?;
    if settings.is_none_or(|settings| settings.npm.is_empty()) {
        return Ok(());
    }

    npm(&["declare".as_ref(), root.as_os_str()]).map(drop)
}

/// Writes what the browser loads for the project's pages from `server`, the analysis the build that just ran holds, and
/// each file as Brotli packs it too where `packs` says so.
pub(crate) fn write(
    server: Option<Server>,
    packs: bool,
    configuration: Configuration,
    color_choice: ColorChoice,
) -> Result<ExitCode, Error> {
    let root = configuration.source.workspace.clone();
    let folder = root.join(FOLDER);
    let refused = |message: &str| {
        eprintln!("error: {message}");

        Ok(ExitCode::FAILURE)
    };
    if let Err(error) = std::fs::create_dir_all(&folder) {
        return refused(&format!("{} could not be written: {error}.", folder.display()));
    }
    let runtime = match install() {
        Ok(install) => install.join("libsharp_runtime.a"),
        Err(message) => return refused(&message),
    };
    let compiled = root.join(".sharp").join(NATIVE);
    if let Err(error) = std::fs::create_dir_all(&compiled) {
        return refused(&format!("{} could not be written: {error}.", compiled.display()));
    }
    let program = compiled.join("app.wasm");
    let compile = NativeCommand {
        executable: program.clone(),
        runtime,
        system: None,
        browser: true,
        names: false,
        sources: None,
        records: None,
        program: None,
        tests: false,
        host: None,
        record: Some(native::record(&root, &program)),
    };
    let code = compile.execute_from(server, configuration, color_choice)?;
    if code != ExitCode::SUCCESS {
        return Ok(code);
    }
    // A file with the same contents keeps its time, so a browser that has it asks for nothing.
    let served = folder.join("app.wasm");
    if std::fs::read(&program).ok() != std::fs::read(&served).ok()
        && let Err(error) = std::fs::copy(&program, &served)
    {
        return refused(&format!("{} could not be written: {error}.", served.display()));
    }
    let bundles = mago_database::workspace::settings(&root)
        .ok()
        .flatten()
        .is_some_and(|settings| !settings.npm.is_empty() || root.join("app/Web.css").is_file());
    let written = if bundles { pack(&root) } else { write_script(&folder) };
    let script = folder.join("app.js");
    let reloads = written.and_then(|()| {
        let held = std::fs::read_to_string(&script)
            .map_err(|error| format!("{} can't be read: {error}.", script.display()))?;
        let bare = held.strip_suffix(RELOAD).unwrap_or(&held);
        let wanted = if std::env::var_os(WATCH).is_some() { format!("{bare}{RELOAD}") } else { bare.to_owned() };
        if wanted == held {
            return Ok(());
        }

        std::fs::write(&script, wanted).map_err(|error| format!("{} could not be written: {error}.", script.display()))
    });
    if let Err(message) = reloads.and_then(|()| compress(&folder, packs)) {
        return refused(&message);
    }
    let name = if packs { "app.wasm.br" } else { "app.wasm" };
    let size = std::fs::metadata(folder.join(name)).map_or(0, |metadata| metadata.len());
    tracing::info!("Compiled the pages for the browser: {} KB.", size.div_ceil(1024));

    Ok(ExitCode::SUCCESS)
}

/// What the page of a watched app ends with: it loads again once the app that runs was built after the page's.
const RELOAD: &str = "
let built;
setInterval(async () => {
  const answer = await fetch('/_sharp/build.txt', { cache: 'no-store' }).catch(() => undefined);
  const build = answer?.ok ? await answer.text() : built;
  if (built !== undefined && build !== built) location.reload();
  built = build;
}, 300);
";

/// Notes the build that runs now, which a page of an earlier one loads again for.
pub(crate) fn mark_build(root: &Path, build: u32) {
    let folder = root.join(FOLDER);
    if folder.is_dir() {
        // The page stays as it is where this can't be written, which the next load mends.
        std::fs::write(folder.join("build.txt"), build.to_string()).ok();
    }
}

/// The install's folder of what the browser needs.
pub(crate) fn install() -> Result<PathBuf, String> {
    let install = Install::find()?;
    let folder = install.php_http.parent().map_or_else(PathBuf::new, |libexec| libexec.join("browser"));
    if folder.join("page.js").is_file() {
        return Ok(folder);
    }

    Err(format!("{} is missing, so this install can't build a page for the browser.", folder.display()))
}

fn pack(root: &Path) -> Result<(), String> {
    npm(&["pack".as_ref(), root.as_os_str(), install()?.as_os_str()]).map(drop)
}

/// The name and the newest version of the package from npm, as `zod` or `zod@^3` names it, and of what draws its
/// components in a page, where it has some and the project lists nothing that does.
pub(crate) fn find(root: &Path, package: &str) -> Result<Vec<(String, String)>, String> {
    let printed = npm(&["find".as_ref(), root.as_os_str(), package.as_ref()])?;

    Ok(printed
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(name, version)| (name.to_owned(), version.to_owned()))
        .collect())
}

/// The view of Lucide's icon of the name.
pub(crate) fn icon(root: &Path, name: &str) -> Result<String, String> {
    npm(&["icon".as_ref(), root.as_os_str(), name.as_ref()])
}

/// Runs the program that handles the packages from npm, which Bun runs on the machine that builds and nowhere else, and
/// gives what it prints.
fn npm(arguments: &[&OsStr]) -> Result<String, String> {
    let script = install()?.join(NPM);
    let bun = std::env::var_os("SHARP_BUN").unwrap_or_else(|| "bun".into());
    let output = mago_database::process::output(Command::new(&bun).arg(script).args(arguments));
    match output {
        Ok(output) if output.status.success() => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
        Ok(output) => Err(String::from_utf8_lossy(&output.stderr).trim().to_owned()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(
            "Bun installs and packs the packages from npm, and no `bun` is on the PATH. Install it from https://bun.sh.".to_owned(),
        ),
        Err(error) => Err(format!("sharp can't run {}: {error}.", bun.display())),
    }
}

/// Writes the script of an app that uses no package from npm, without its comments and its indentation.
fn write_script(folder: &Path) -> Result<(), String> {
    let source = install()?.join("page.js");
    let script =
        std::fs::read_to_string(&source).map_err(|error| format!("{} can't be read: {error}.", source.display()))?;
    let mut lines = String::with_capacity(script.len());
    for line in script.lines().map(str::trim_start) {
        if !line.is_empty() && !line.starts_with("//") && !line.starts_with("/**") {
            lines.push_str(line);
            lines.push('\n');
        }
    }
    let path = folder.join("app.js");

    std::fs::write(&path, lines + START).map_err(|error| format!("{} could not be written: {error}.", path.display()))
}

/// Writes each file of the folder as Brotli packs it too, which the server sends to a browser that takes it. Where
/// `packs` is false it leaves no packed file that an earlier build wrote of other contents.
fn compress(folder: &Path, packs: bool) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("{} could not be written: {error}.", folder.display());
    let files: Vec<PathBuf> = std::fs::read_dir(folder).map_err(failed)?.flatten().map(|entry| entry.path()).collect();
    for file in files {
        let kinds = ["js", "css", "wasm"];
        if !file.extension().is_some_and(|extension| kinds.iter().any(|kind| extension == *kind)) {
            continue;
        }
        let mut name = file.clone().into_os_string();
        name.push(".br");
        let modified = |path: &Path| std::fs::metadata(path).and_then(|metadata| metadata.modified());
        if modified(Path::new(&name)).is_ok_and(|packed| modified(&file).is_ok_and(|file| packed >= file)) {
            continue;
        }
        if !packs {
            std::fs::remove_file(name).ok();
            continue;
        }
        let bytes = std::fs::read(&file).map_err(failed)?;
        let mut packed = Vec::new();
        brotli::CompressorWriter::new(&mut packed, 1 << 16, 11, 22).write_all(&bytes).map_err(failed)?;
        std::fs::write(name, packed).map_err(failed)?;
    }

    Ok(())
}
