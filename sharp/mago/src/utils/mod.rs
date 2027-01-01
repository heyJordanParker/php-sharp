use std::borrow::Cow;
use std::io::IsTerminal;
use std::io::Write;
use std::path::Path;

use clap::ColorChoice;
use diffy::PatchFormatter;

use mago_analyzer::settings::Settings as AnalyzerSettings;
use mago_database::change::ChangeLog;
use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_database::file::File;
use mago_database::loader::Manifests;
use mago_database::loader::nearest_manifest;
use mago_formatter::settings::FormatSettings;
use mago_guard::settings::Settings as GuardSettings;
use mago_linter::settings::RulesSettings;
use mago_linter::settings::Settings;
use mago_orchestrator::Orchestrator;
use mago_orchestrator::OrchestratorConfiguration;
#[cfg(feature = "native")]
use mago_orchestrator::Prepare;
use mago_reporting::ColorChoice as ReportingColorChoice;

use crate::config::Configuration;
use crate::config::source::EXTENSIONS;
use crate::consts::MARKUP_EXTENSION;
use crate::consts::SHARP_EXTENSION;
use crate::error::Error;

pub mod git;
pub mod logger;
pub mod progress;

/// Writes `bytes` to a new file beside `path` and renames it over `path`, so a reader sees the old file or the new
/// one, never part of one. The file gets the mode any new file gets, `0644` under the usual umask, so a server that
/// runs PHP as another user reads it. A folder that can't be created is named as the folder, and every other failure as
/// a failed write of `path`.
pub(crate) fn write_by_rename(path: &Path, bytes: &[u8]) -> Result<(), DatabaseError> {
    let folder = path.parent().unwrap_or(path);
    std::fs::create_dir_all(folder).map_err(|error| DatabaseError::io(IOAction::CreateFolder, folder, error))?;

    temp_file_in(folder)
        .and_then(|file| rename_into(path, file, bytes))
        .map_err(|error| DatabaseError::io(IOAction::WriteFile, path, error))
}

/// A new temp file in `folder`, with the mode any new file gets, for [`rename_into`].
pub(crate) fn temp_file_in(folder: &Path) -> std::io::Result<tempfile::NamedTempFile> {
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));

    builder.tempfile_in(folder)
}

/// Writes `bytes` to `file`, a temp file in `path`'s folder, and renames it over `path`, as [`write_by_rename`] says.
pub(crate) fn rename_into(path: &Path, mut file: tempfile::NamedTempFile, bytes: &[u8]) -> std::io::Result<()> {
    file.write_all(bytes)?;
    let (file, written) = file.keep().map_err(|error| error.error)?;
    drop(file);

    // `NamedTempFile::persist` renames with `MoveFileExW` alone, which fails on Windows while a reader holds the old
    // file open. `std::fs::rename` then falls back to a POSIX rename, which replaces it when every reader opened it with
    // `FILE_SHARE_DELETE`, as Rust's `File::open` does, and leaves each reader the old file.
    std::fs::rename(&written, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&written);
    })
}

/// Determines whether colors should be used on stdout, by the rule [`ReportingColorChoice::should_use_colors`] holds.
#[inline]
pub fn should_use_colors(color_choice: ColorChoice) -> bool {
    let color_choice = match color_choice {
        ColorChoice::Auto => ReportingColorChoice::Auto,
        ColorChoice::Always => ReportingColorChoice::Always,
        ColorChoice::Never => ReportingColorChoice::Never,
    };

    color_choice.should_use_colors(std::io::stdout().is_terminal())
}

/// Configures global color settings based on the color choice.
///
/// This should be called early in the application to ensure consistent color behavior
/// across all crates that respect global color settings (like `colored`).
#[inline]
pub fn configure_colors(color_choice: ColorChoice) {
    let use_colors = should_use_colors(color_choice);
    colored::control::set_override(use_colors);
}

/// Whether the project in `workspace` is a package other projects install: its `composer.json` `type` is `library`.
fn is_library_package(workspace: &Path) -> bool {
    std::fs::read_to_string(workspace.join("composer.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .is_some_and(|composer| composer.get("type").and_then(serde_json::Value::as_str) == Some("library"))
}

/// The folder of each package the project at `root` installs that sits in the project's own folder, as a `path` entry
/// lists it, from `root` and ending in `/`.
pub(crate) fn project_packages(root: &Path) -> Vec<String> {
    let Some(manifest) = nearest_manifest(root, &mut Manifests::default()) else {
        return Vec::new();
    };
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());

    manifest
        .package_folders()
        .filter_map(|folder| {
            let folder = folder.canonicalize().ok()?;
            let folder = folder.strip_prefix(&root).ok()?.to_string_lossy().replace('\\', "/");

            (!folder.is_empty() && !folder.starts_with("vendor/")).then(|| format!("{folder}/"))
        })
        .collect()
}

pub(crate) fn create_orchestrator<'a>(
    configuration: &'a Configuration,
    color_choice: ColorChoice,
    use_progress_bars: bool,
    enable_diff: bool,
) -> Orchestrator<'a> {
    let glob = configuration.source.glob.to_database_settings();
    let linter_settings = Settings { php_version: configuration.php_version, rules: RulesSettings::default(), glob };

    let orchestrator_config = OrchestratorConfiguration {
        php_version: configuration.php_version,
        parser_settings: configuration.parser.to_settings(),
        analyzer_settings: AnalyzerSettings {
            use_colors: should_use_colors(color_choice),
            diff: enable_diff,
            library_package: is_library_package(&configuration.source.workspace),
            plain_uses: configuration.is_sharp_toml_project,
            extension_host_files: configuration.host_files.clone(),
            project_packages: project_packages(&configuration.source.workspace),
            ..AnalyzerSettings::new(configuration.php_version)
        },
        linter_settings,
        guard_settings: GuardSettings::default(),
        formatter_settings: FormatSettings::default(),
        disable_default_analyzer_plugins: false,
        analyzer_plugins: vec![],
        use_progress_bars,
        use_colors: should_use_colors(color_choice),
        paths: configuration.source.paths.clone(),
        excludes: configuration.source.excludes.iter().map(|p| p.as_ref()).collect(),
        extensions: EXTENSIONS.to_vec(),
        includes: configuration.source.includes.clone(),
        patches: Vec::new(),
        glob,
    };

    #[allow(unused_mut, reason = "only a build with the native compiler draws pages")]
    let mut orchestrator = Orchestrator::new(orchestrator_config);
    #[cfg(feature = "native")]
    {
        let workspace = configuration.source.workspace.clone();
        orchestrator
            .set_prepare(Prepare(Box::new(move |database| crate::commands::script::prepare(&workspace, database))));
    }

    orchestrator
}

/// Leaves PHP# files out of a tool that reads only PHP, so a scan never reads them: the extension filter leaves out
/// those of the folders it reads, and a source path that names a PHP# file, as a classmap entry can, goes too.
///
/// A PHP# file named on the command line, which replaces the source paths after this, bypasses both, so the tool
/// refuses it with an error.
pub(crate) fn skip_sharp_files(orchestrator: &mut Orchestrator<'_>) {
    let is_sharp = |path: &String| {
        std::path::Path::new(path)
            .extension()
            .is_some_and(|extension| extension == SHARP_EXTENSION || extension == MARKUP_EXTENSION)
    };
    orchestrator.config.extensions.retain(|extension| *extension != SHARP_EXTENSION && *extension != MARKUP_EXTENSION);
    orchestrator.config.paths.retain(|path| !is_sharp(path));
}

/// Processes the result of a modifying a single file.
///
/// This function compares the original file content with the newly modified content.
/// If there's a difference, it either prints a colorized diff to the console (if in
/// `dry_run` mode) or records an update operation in the provided [`ChangeLog`].
///
/// # Arguments
///
/// * `change_log`: The log where file updates are recorded when not in dry-run mode.
/// * `file`: The original file, used for comparison and context.
/// * `modified_contents`: The newly modified content.
/// * `dry_run`: If `true`, a diff is printed to standard output; otherwise, the
///   change is recorded in the `change_log`.
///
/// # Returns
///
/// Returns `true` if the file content was changed, `false` otherwise.
pub fn apply_update(
    change_log: &ChangeLog,
    file: &File,
    modified_contents: &[u8],
    dry_run: bool,
    color_choice: ColorChoice,
) -> Result<bool, Error> {
    if file.contents() == modified_contents {
        return Ok(false);
    }

    if dry_run {
        let original = String::from_utf8_lossy(file.contents());
        let modified = String::from_utf8_lossy(modified_contents);
        let patch = diffy::create_patch(&original, &modified);
        let mut formatter = PatchFormatter::new();

        if should_use_colors(color_choice) {
            formatter = formatter.with_color();
        };

        println!("diff of '{}':", mago_bytes::BytesDisplay(&file.name));
        println!("{}", formatter.fmt_patch(&patch));
    } else {
        change_log.update(file.id, Cow::Owned(modified_contents.to_vec()))?;
    }

    Ok(true)
}
