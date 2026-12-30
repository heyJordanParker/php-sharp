//! Configuration management for Mago CLI.
//!
//! The project's settings are its `composer.json`'s, read as Composer reads them: `require.php` is the PHP version,
//! `autoload` and `autoload-dev` name the sources, `autoload.exclude-from-classmap` what they leave out, and
//! `extra.sharp` holds `server` and `extension-hosts`. A `mago.toml` is refused, naming where its first setting moved.
//!
//! # Effective precedence (lowest → highest)
//!
//! 1. Built-in defaults.
//! 2. `composer.json`.
//! 3. Environment variables (top-level scalars only — see below).
//! 4. CLI overrides (e.g. `--php-version`, `--threads`).
//!
//! # Environment variables
//!
//! Mago officially recognises only the following top-level overrides. Anything else
//! prefixed `MAGO_` is reserved for internal use and may be silently ignored:
//!
//! - `MAGO_PHP_VERSION` → `php-version`
//! - `MAGO_THREADS` → `threads`
//! - `MAGO_STACK_SIZE` → `stack-size`
//! - `MAGO_ALLOW_UNSUPPORTED_PHP_VERSION` → `allow-unsupported-php-version`
//! - `MAGO_NO_VERSION_CHECK` → `no-version-check`
//! - `MAGO_EDITOR_URL` → `editor-url`
//!
//! `MAGO_REPORTING_FORMAT` is checked with them, though no configuration key holds it: it sets the reporting
//! format's default.
//!
//! For anything deeper, edit `composer.json`.
//!
//! # Normalization and validation
//!
//! After loading, the configuration is normalized:
//!
//! - Thread count defaults to logical CPU count if zero.
//! - Stack size is clamped between minimum and maximum bounds.
//! - PHP version compatibility is validated against the supported range.
//! - Source paths are resolved and validated.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::fmt::Debug;
use std::path::Path;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use mago_database::workspace::Scope;
use mago_php_version::PHPVersion;
use mago_reporting::ReportingFormat;
use serde_json::Value;
use toml_edit::Array;
use toml_edit::DocumentMut;
use toml_edit::Item;

use crate::config::extension::ExtensionHostConfiguration;
use crate::config::parser::ParserConfiguration;
use crate::config::server::ServerConfiguration;
use crate::config::source::SourceConfiguration;
use crate::consts::*;
use crate::error::Error;

pub mod extension;
pub mod parser;
pub mod server;
pub mod source;

/// Default value for threads configuration field.
fn default_threads() -> usize {
    *LOGICAL_CPUS
}

/// Default value for stack_size configuration field.
fn default_stack_size() -> usize {
    DEFAULT_STACK_SIZE
}

/// Default value for php_version configuration field.
fn default_php_version() -> PHPVersion {
    DEFAULT_PHP_VERSION
}

/// Default value for source configuration field.
fn default_source_configuration() -> SourceConfiguration {
    SourceConfiguration::from_workspace(CURRENT_DIR.clone())
}

// Pre-baked env-var names. Keeps the prefix in sync with `ENVIRONMENT_PREFIX` (see assertion
// below) without paying for `format!` allocations on every load.
const ENV_PHP_VERSION: &str = "MAGO_PHP_VERSION";
const ENV_THREADS: &str = "MAGO_THREADS";
const ENV_STACK_SIZE: &str = "MAGO_STACK_SIZE";
const ENV_ALLOW_UNSUPPORTED_PHP_VERSION: &str = "MAGO_ALLOW_UNSUPPORTED_PHP_VERSION";
const ENV_NO_VERSION_CHECK: &str = "MAGO_NO_VERSION_CHECK";
const ENV_EDITOR_URL: &str = "MAGO_EDITOR_URL";
const ENV_REPORTING_FORMAT: &str = "MAGO_REPORTING_FORMAT";

/// The variables of the environment a run reads, by name: the process's in `main`, as [`process_environment`] takes
/// them once, and a map a test gives. The configuration and mago's cache folder come from them, never from the
/// process's environment read again, which every test of a binary shares.
pub type Environment = BTreeMap<OsString, OsString>;

/// The process's environment, with `HOME` the user's home folder when the process sets none, as `std::env::home_dir`
/// finds it.
pub fn process_environment() -> Environment {
    let mut environment: Environment = std::env::vars_os().collect();
    if let Some(home) = std::env::home_dir() {
        environment.entry(OsString::from("HOME")).or_insert_with(|| home.into_os_string());
    }

    environment
}

/// The variables of the process that name the home folder and the folder of mago's cache, alone, so a test finds the
/// extension SDK the machine installed and reads no `MAGO_*` override.
#[cfg(test)]
pub(crate) fn test_environment() -> Environment {
    const KEPT: [&str; 3] = ["HOME", "XDG_CACHE_HOME", "LOCALAPPDATA"];

    process_environment().into_iter().filter(|(name, _)| KEPT.iter().any(|kept| name == kept)).collect()
}

/// The value of the variable `name` in `environment`, unless it is unset or not UTF-8.
fn variable<'environment>(environment: &'environment Environment, name: &str) -> Option<&'environment str> {
    environment.get(OsStr::new(name)).and_then(|value| value.to_str())
}

/// Returns the reporting format `MAGO_REPORTING_FORMAT` names in `environment`, or `None` when it is unset.
///
/// # Errors
///
/// Returns `EnvVarParse` when the variable names no reporting format.
pub(crate) fn env_reporting_format(environment: &Environment) -> Result<Option<ReportingFormat>, Error> {
    let Some(name) = variable(environment, ENV_REPORTING_FORMAT) else {
        return Ok(None);
    };

    name.to_ascii_lowercase()
        .parse()
        .map(Some)
        .map_err(|e| Error::EnvVarParse { name: ENV_REPORTING_FORMAT, source: Box::new(e) })
}

const _: () = {
    // Compile-time guard: if anyone changes `ENVIRONMENT_PREFIX`, this file must be updated
    // too. We do a byte-by-byte comparison since `&str` equality isn't const-stable yet.
    let bytes = ENVIRONMENT_PREFIX.as_bytes();

    assert!(bytes.len() == 4 && bytes[0] == b'M' && bytes[1] == b'A' && bytes[2] == b'G' && bytes[3] == b'O');
};

/// The command-line flags [`Configuration::load`] takes, each `None` or `false` when the user did not pass it.
#[derive(Debug, Clone, Default)]
pub struct CliOverrides {
    /// `--workspace`.
    pub workspace: Option<PathBuf>,
    /// `--php-version`.
    pub php_version: Option<PHPVersion>,
    /// `--threads`.
    pub threads: Option<usize>,
    /// `--allow-unsupported-php-version`.
    pub allow_unsupported_php_version: bool,
    /// `--no-version-check`.
    pub no_version_check: bool,
    /// `--no-extensions`.
    pub no_extensions: bool,
}

/// The main configuration structure for Mago CLI.
///
/// Aggregates all settings: top-level scalars (`php-version`, `threads`, …) plus
/// the parser's, the extension hosts' and the server's settings.
///
/// Loaded by [`Configuration::load`]; see the [module-level documentation](self) for the
/// full precedence order.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Configuration {
    /// Number of worker threads for parallel processing.
    ///
    /// Controls the thread pool size used by Rayon for parallel operations.
    /// If set to 0, defaults to the number of logical CPUs available.
    /// Can be overridden via `MAGO_THREADS` environment variable or `--threads` CLI flag.
    #[serde(default = "default_threads")]
    pub threads: usize,

    /// Stack size for each worker thread in bytes.
    ///
    /// Determines the maximum stack size allocated for each thread in the thread pool.
    /// Must be between `MINIMUM_STACK_SIZE` and `MAXIMUM_STACK_SIZE`.
    /// If set to 0, uses `MAXIMUM_STACK_SIZE`. Values outside the valid range are
    /// automatically clamped during normalization.
    #[serde(default = "default_stack_size")]
    pub stack_size: usize,

    /// Target PHP version for parsing and analysis.
    ///
    /// Specifies which PHP version to assume when parsing code and performing analysis.
    /// This affects syntax parsing rules, available built-in functions, and type checking.
    /// Can be overridden via `MAGO_PHP_VERSION` environment variable or `--php-version` CLI flag.
    #[serde(default = "default_php_version")]
    pub php_version: PHPVersion,

    /// Whether to allow PHP versions not officially supported by Mago.
    ///
    /// When enabled, Mago will not fail if the specified PHP version is outside the
    /// officially supported range. Use with caution as behavior may be unpredictable.
    /// Can be enabled via `MAGO_ALLOW_UNSUPPORTED_PHP_VERSION` environment variable
    /// or `--allow-unsupported-php-version` CLI flag.
    #[serde(default)]
    pub allow_unsupported_php_version: bool,

    /// Whether to silence the project version drift warning.
    ///
    /// Affects only the minor / patch drift warning emitted when the installed
    /// mago binary does not match the `version` pinned in `mago.toml`. A major
    /// drift is always fatal and is *not* affected by this flag; the whole
    /// point of a major pin is to stop runs across incompatible config schemas.
    ///
    /// Can be enabled via `MAGO_NO_VERSION_CHECK` environment variable or
    /// `--no-version-check` CLI flag.
    #[serde(default)]
    pub no_version_check: bool,

    /// Source discovery and workspace configuration.
    ///
    /// Defines the workspace root, source paths to scan, and exclusion patterns.
    /// This configuration determines which PHP files are loaded into the database
    /// for analysis, linting, or formatting.
    #[serde(default = "default_source_configuration")]
    pub source: SourceConfiguration,

    /// External extension host pools keyed by a stable local name.
    ///
    /// Each entry starts a pool of identical worker processes. Every process
    /// advertises the same logical extensions to Mago.
    #[serde(default)]
    pub extension_hosts: BTreeMap<String, ExtensionHostConfiguration>,

    /// Parser configuration.
    ///
    /// Controls how PHP code is parsed, including lexer-level settings
    /// like short open tag support. Defaults to standard PHP parsing behavior
    /// if not specified in the config file.
    #[serde(default)]
    pub parser: ParserConfiguration,

    /// The file of each enabled extension host, relative to the workspace, which the analysis reads as a source and
    /// the linter, the formatter and the guard leave out.
    #[serde(skip)]
    #[schemars(skip)]
    pub host_files: Vec<String>,

    /// The files `sharp test --break` writes its breaks into, by their names from the workspace.
    #[serde(skip)]
    #[schemars(skip)]
    pub breaking_files: Vec<String>,

    /// The folders `composer.json`'s `autoload-dev` names, the project's tests, which only `sharp test` checks and
    /// compiles, as only `cargo test` builds a crate's tests.
    #[serde(skip)]
    #[schemars(skip)]
    pub test_paths: Vec<String>,

    /// The project's manifest, loaded once from its `sharp.toml` or `composer.json`, which each command that reads the
    /// project's settings takes from here.
    #[serde(skip)]
    #[schemars(skip)]
    pub project: Value,

    /// Whether the project's file is a `sharp.toml`.
    #[serde(skip)]
    #[schemars(skip)]
    pub is_sharp_toml_project: bool,

    /// Whether the workspace is the standard library's own package, which builds from its own sources.
    #[serde(skip)]
    #[schemars(skip)]
    pub is_standard_library: bool,

    /// Whether the run is `sharp publish`, whose compiled project is the same in every checkout of one source.
    #[serde(skip)]
    #[schemars(skip)]
    pub publishing: bool,

    /// php-http's address and limits, which `mago compile` writes into each build it publishes as `server.json`.
    #[serde(default)]
    pub server: ServerConfiguration,

    /// The project's name, its last part when it has a vendor, which `server.json` carries to php-http.
    #[serde(skip)]
    pub project_name: String,

    /// Editor URL template for OSC 8 terminal hyperlinks on file paths in diagnostics.
    ///
    /// When set, file paths in diagnostic output become clickable links in terminals
    /// that support OSC 8 hyperlinks (e.g., iTerm2, Wezterm, Kitty, Windows Terminal).
    ///
    /// Supported placeholders:
    /// - `%file%` — absolute file path
    /// - `%rel_file%` — workspace-relative file path
    /// - `%line%` — line number
    /// - `%column%` — column number
    ///
    /// Can be set via `MAGO_EDITOR_URL` environment variable or `editor-url` in `mago.toml`.
    #[serde(default)]
    pub editor_url: Option<String>,

    /// The command-line flags [`Self::load`] applied.
    ///
    /// Watch mode loads the configuration again with them, so a flag the user passed still wins, and a value the
    /// file or the environment gave is read again.
    #[serde(skip)]
    #[schemars(skip)]
    pub cli_overrides: CliOverrides,

    /// The environment [`Self::load`] read, which names mago's cache folder. Watch mode loads the configuration
    /// again from it.
    #[serde(skip)]
    #[schemars(skip)]
    pub environment: Environment,
}

impl Configuration {
    /// Reads the project's `composer.json` and applies the environment and the command line over it, then
    /// normalizes the result. A project that still holds a `mago.toml` is read with its settings in their
    /// `composer.json` places, and its `[source]` paths, includes and excludes as written.
    ///
    /// `cli_overrides` holds the command-line flags. `--allow-unsupported-php-version` and `--no-version-check` only
    /// ever turn their setting on, and `--no-extensions` turns every extension host off after its settings are
    /// checked. `environment` holds the `MAGO_*` overrides, and the configuration keeps it.
    pub fn load(cli_overrides: CliOverrides, environment: Environment) -> Result<Configuration, Error> {
        let workspace_dir = cli_overrides.workspace.clone().unwrap_or_else(|| CURRENT_DIR.to_path_buf());

        let mut configuration = Configuration::from_workspace(workspace_dir.clone());
        let mut manifest = read_manifest(&workspace_dir)?;
        let mut source = None;
        if let Some((table, content)) = read_mago_toml(&workspace_dir)? {
            if let Some(refusal) = deleted_key(&table, &content) {
                return Err(Error::MagoTomlKeyDeleted(refusal));
            }
            if let Some(require) = manifest.get_mut("require").and_then(Value::as_object_mut) {
                require.remove("php");
            }
            if let Some(threads) = table.get("threads").and_then(toml::Value::as_integer) {
                configuration.threads = usize::try_from(threads).unwrap_or(configuration.threads);
            }
            manifest = moved_manifest(&workspace_dir, &table, manifest)?.0;
            source = table.get("source").cloned();
        }
        configuration.read_composer_json(&workspace_dir, &manifest)?;
        if let Some(source) = source {
            let list = |key: &str| -> Vec<String> {
                source
                    .get(key)
                    .and_then(toml::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_owned)
                    .collect()
            };
            configuration.source.paths = list("paths");
            configuration.source.includes = list("includes");
            configuration.source.excludes = list("excludes");
        }

        configuration.read_standard_library();
        configuration.apply_env_overrides(&environment)?;

        if cli_overrides.allow_unsupported_php_version && !configuration.allow_unsupported_php_version {
            tracing::warn!("Allowing unsupported PHP versions.");

            configuration.allow_unsupported_php_version = true;
        }

        if cli_overrides.no_version_check && !configuration.no_version_check {
            tracing::info!("Silencing project version drift warning.");

            configuration.no_version_check = true;
        }

        if let Some(php_version) = cli_overrides.php_version {
            tracing::info!("Overriding PHP version with {}.", php_version);

            configuration.php_version = php_version;
        }

        if let Some(threads) = cli_overrides.threads {
            tracing::info!("Overriding thread count with {}.", threads);

            configuration.threads = threads;
        }

        if let Some(workspace) = &cli_overrides.workspace {
            configuration.source.workspace = workspace.clone();
        }

        if configuration.editor_url.is_none() {
            configuration.editor_url = detect_editor_url(&environment);
        }

        configuration.normalize()?;

        configuration.environment = environment;
        // A run with no extension host reads the same sources, the hosts' files and their SDK, as a run with them, so
        // the two analyze and compile one project.
        configuration.read_hosts_code();
        if cli_overrides.no_extensions {
            configuration.extension_hosts.clear();
        }
        configuration.cli_overrides = cli_overrides;

        Ok(configuration)
    }

    /// Reads the standard library from the install of the running `sharp`, spec section 2, as `rustc` reads the std of
    /// its own toolchain: its folder joins the includes, and a copy a project's `vendor/` holds is never read, whatever
    /// its version. The library's own package builds from its own sources instead.
    fn read_standard_library(&mut self) {
        if self.is_standard_library {
            return;
        }
        let vendor = self.source.includes.first().cloned().unwrap_or_else(|| "vendor".to_owned());
        self.source.excludes.push(format!("{vendor}/{}", mago_database::loader::STANDARD_LIBRARY_PACKAGE));
        // Each install of the engine the `heyjordanparker/mago-sharp` package downloads holds the library twice, as
        // `libexec/sharp/library` and as the link `bin/library`. A run of an install reads the folder it finds, so the
        // link is a second name for it and the copy of every other install is a second copy of the package.
        let library = standard_library_folder();
        let installs = format!("{vendor}/heyjordanparker/mago-sharp/composer/bin");
        self.source.excludes.push(format!("{installs}/*/bin/library/**"));
        let found = std::fs::read_dir(self.source.workspace.join(&installs)).into_iter().flatten().flatten();
        for install in found {
            let copy = format!("{installs}/{}/libexec/sharp/library", install.file_name().to_string_lossy());
            if std::fs::canonicalize(self.source.workspace.join(&copy)).ok() != library {
                self.source.excludes.push(copy);
            }
        }
        if let Some(library) = standard_library_folder() {
            self.source.includes.push(library.to_string_lossy().into_owned());
        }
    }

    /// Reads the project's settings from its `composer.json`, as Composer reads them: the PHP version `require.php`
    /// names, each folder and file of `autoload` and `autoload-dev` as the sources, `autoload.exclude-from-classmap` as
    /// what the sources leave out, the vendor folder, when it exists, as code the sources call, even inside a source
    /// folder, as Composer's class map leaves it out of a `./` folder,
    /// and `extra.sharp`'s `server` and `extension-hosts`. A project that names no source builds the project shape,
    /// `app` and `tests`. A named path that doesn't exist is no source, as Composer skips it.
    fn read_composer_json(&mut self, workspace: &Path, manifest: &Value) -> Result<(), Error> {
        if let Some(name) = manifest.get("name").and_then(Value::as_str) {
            self.project_name = name.rsplit('/').next().unwrap_or(name).to_owned();
        }
        if let Some(version) = manifest.pointer("/require/php").and_then(Value::as_str).and_then(lowest_php_version) {
            self.php_version = version;
        }
        let mut paths = Vec::new();
        let mut test_paths = Vec::new();
        for section in ["autoload", "autoload-dev"] {
            let Some(autoload) = manifest.get(section) else {
                continue;
            };
            let paths = if section == "autoload" { &mut paths } else { &mut test_paths };
            for standard in ["psr-4", "psr-0"] {
                for folders in
                    autoload.get(standard).and_then(Value::as_object).into_iter().flat_map(|map| map.values())
                {
                    match folders {
                        Value::String(folder) => paths.push(folder.clone()),
                        Value::Array(folders) => {
                            paths.extend(folders.iter().filter_map(Value::as_str).map(str::to_owned))
                        }
                        _ => {}
                    }
                }
            }
            for list in ["classmap", "files"] {
                paths.extend(
                    autoload
                        .get(list)
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned),
                );
            }
        }
        self.project = manifest.clone();
        self.is_sharp_toml_project = workspace.join(mago_database::project::FILE).is_file();
        if paths.is_empty() && test_paths.is_empty() {
            paths = vec!["app".to_owned()];
            test_paths = vec!["tests".to_owned()];
        }
        let found = |paths: &[String]| -> Vec<String> {
            paths
                .iter()
                .map(|path| path.trim_end_matches('/').to_owned())
                .filter(|path| !path.is_empty() && workspace.join(path).exists())
                .collect()
        };
        let found_paths = found(&paths);
        self.source.paths = if found_paths.is_empty() { vec!["app".to_owned()] } else { found_paths };
        self.test_paths = found(&test_paths).into_iter().filter(|path| !self.source.paths.contains(path)).collect();
        self.is_standard_library =
            manifest.get("name").and_then(Value::as_str) == Some(mago_database::loader::STANDARD_LIBRARY_PACKAGE);
        let vendor = manifest.pointer("/config/vendor-dir").and_then(Value::as_str).unwrap_or("vendor");
        self.source.includes = if workspace.join(vendor).is_dir() { vec![vendor.to_owned()] } else { Vec::new() };
        self.source.excludes = manifest
            .pointer("/autoload/exclude-from-classmap")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let file = project_file(workspace);
        if let Some(server) = manifest.pointer("/extra/sharp/server") {
            self.server = serde_json::from_value(server.clone())
                .map_err(|e| Error::ParseConfigFile { path: file.clone(), source: Box::new(e) })?;
        }
        if let Some(hosts) = manifest.pointer("/extra/sharp/extension-hosts") {
            self.extension_hosts = serde_json::from_value(hosts.clone())
                .map_err(|e| Error::ParseConfigFile { path: file, source: Box::new(e) })?;
        }

        Ok(())
    }

    /// Apply environment-variable overrides for the small set of documented top-level
    /// scalar fields. We do **not** auto-map nested keys — anyone who needs to override
    /// nested settings does so via the config file. The supported variables are:
    ///
    /// - `MAGO_PHP_VERSION` — overrides `php-version`
    /// - `MAGO_THREADS` — overrides `threads`
    /// - `MAGO_STACK_SIZE` — overrides `stack-size`
    /// - `MAGO_ALLOW_UNSUPPORTED_PHP_VERSION` — overrides `allow-unsupported-php-version`
    /// - `MAGO_NO_VERSION_CHECK` — overrides `no-version-check`
    /// - `MAGO_EDITOR_URL` — overrides `editor-url`
    ///
    /// It also checks `MAGO_REPORTING_FORMAT`, which the reporting format's default reads, so a value that names
    /// no format stops the command here.
    fn apply_env_overrides(&mut self, environment: &Environment) -> Result<(), Error> {
        if let Some(v) = variable(environment, ENV_PHP_VERSION) {
            self.php_version =
                v.parse().map_err(|e| Error::EnvVarParse { name: ENV_PHP_VERSION, source: Box::new(e) })?;
        }
        if let Some(v) = variable(environment, ENV_THREADS) {
            self.threads = v.parse().map_err(|e| Error::EnvVarParse { name: ENV_THREADS, source: Box::new(e) })?;
        }
        if let Some(v) = variable(environment, ENV_STACK_SIZE) {
            self.stack_size =
                v.parse().map_err(|e| Error::EnvVarParse { name: ENV_STACK_SIZE, source: Box::new(e) })?;
        }
        if let Some(v) = variable(environment, ENV_ALLOW_UNSUPPORTED_PHP_VERSION) {
            self.allow_unsupported_php_version = parse_bool(v)
                .map_err(|e| Error::EnvVarParse { name: ENV_ALLOW_UNSUPPORTED_PHP_VERSION, source: Box::new(e) })?;
        }
        if let Some(v) = variable(environment, ENV_NO_VERSION_CHECK) {
            self.no_version_check =
                parse_bool(v).map_err(|e| Error::EnvVarParse { name: ENV_NO_VERSION_CHECK, source: Box::new(e) })?;
        }
        if let Some(v) = variable(environment, ENV_EDITOR_URL) {
            self.editor_url = Some(v.to_owned());
        }
        env_reporting_format(environment)?;
        Ok(())
    }

    /// Creates a default configuration anchored to a specific workspace directory.
    ///
    /// This constructor initializes a configuration with sensible defaults suitable
    /// for immediate use.
    ///
    /// # Default Values
    ///
    /// - **threads**: Number of logical CPUs available on the system
    /// - **stack_size**: `DEFAULT_STACK_SIZE` (typically 8MB)
    /// - **php_version**: `DEFAULT_PHP_VERSION` (latest stable PHP version)
    /// - **allow_unsupported_php_version**: `false`
    /// - **source**: Workspace-specific source configuration
    ///
    /// This method is primarily used as the starting point for configuration loading,
    /// with values subsequently overridden by config files and environment variables.
    ///
    /// # Arguments
    ///
    /// * `workspace` - The root directory of the workspace to analyze. This directory
    ///   serves as the base path for relative source paths and is where the database
    ///   will look for PHP files.
    ///
    /// # Returns
    ///
    /// A new `Configuration` instance with default values and the specified workspace.
    pub fn from_workspace(workspace: PathBuf) -> Self {
        Self {
            threads: *LOGICAL_CPUS,
            stack_size: DEFAULT_STACK_SIZE,
            php_version: DEFAULT_PHP_VERSION,
            allow_unsupported_php_version: false,
            no_version_check: false,
            source: SourceConfiguration::from_workspace(workspace),
            extension_hosts: BTreeMap::new(),
            parser: ParserConfiguration::default(),
            host_files: Vec::new(),
            breaking_files: Vec::new(),
            test_paths: Vec::new(),
            project: Value::Null,
            is_sharp_toml_project: false,
            is_standard_library: false,
            publishing: false,
            server: ServerConfiguration::default(),
            project_name: String::new(),
            editor_url: None,
            cli_overrides: CliOverrides::default(),
            environment: Environment::new(),
        }
    }

    /// Makes the tests sources too, as `sharp test` compiles them.
    pub fn include_tests(&mut self) {
        let tests = std::mem::take(&mut self.test_paths);
        self.source.paths.extend(tests);
    }

    /// Makes every file that can use a declaration of the project a source: its tests, and the app and tests of each
    /// project of its workspace that uses it. `sharp show`, `sharp rename` and `sharp move` answer from them.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the workspace.
    pub fn include_every_use(&mut self) -> Result<(), Error> {
        self.include_tests();
        let folder = &self.source.workspace;
        let folder = std::path::absolute(folder).map_err(|error| Error::Workspace(error.to_string()))?;
        if let Some(Scope::Member(found, index)) = mago_database::workspace::find(&folder).map_err(Error::Workspace)?
            && let Some(member) = found.members.get(index)
        {
            for user in found.users_of(&member.folder) {
                let from_here = mago_database::workspace::relative(&member.folder, &user);
                self.source.paths.extend(
                    ["app", "tests"]
                        .into_iter()
                        .filter(|path| user.join(path).is_dir())
                        .map(|path| format!("{from_here}/{path}")),
                );
            }
        }

        Ok(())
    }

    /// Refuses a run under a `php-version` outside the supported range unless `allow-unsupported-php-version` is
    /// set.
    pub fn check_versions(&self) -> Result<(), Error> {
        if !self.allow_unsupported_php_version {
            if self.php_version < MINIMUM_PHP_VERSION {
                return Err(Error::PHPVersionIsTooOld(MINIMUM_PHP_VERSION, self.php_version));
            }

            if self.php_version > MAXIMUM_PHP_VERSION {
                return Err(Error::PHPVersionIsTooNew(MAXIMUM_PHP_VERSION, self.php_version));
            }
        }

        Ok(())
    }
}

impl Configuration {
    /// Normalizes and validates configuration values.
    ///
    /// This method ensures that all configuration values are within acceptable ranges
    /// and makes sensible adjustments where needed. It is called automatically by
    /// [`load`](Self::load) after merging all configuration sources.
    ///
    /// # Normalization Rules
    ///
    /// ## Thread Count
    ///
    /// - If set to `0`: Defaults to the number of logical CPUs
    /// - Otherwise: Uses the configured value as-is
    ///
    /// ## Stack Size
    ///
    /// - If set to `0`: Uses `MAXIMUM_STACK_SIZE`
    /// - If greater than `MAXIMUM_STACK_SIZE`: Clamped to `MAXIMUM_STACK_SIZE`
    /// - If less than `MINIMUM_STACK_SIZE`: Clamped to `MINIMUM_STACK_SIZE`
    /// - Otherwise: Uses the configured value as-is
    ///
    /// ## Source Configuration
    ///
    /// Delegates to [`SourceConfiguration::normalize`] to validate workspace paths
    /// and resolve relative paths.
    ///
    /// # Returns
    ///
    /// - `Ok(())` if normalization succeeded
    /// - `Err(Error)` if source normalization failed (e.g., invalid workspace path)
    ///
    /// # Side Effects
    ///
    /// This method logs warnings and informational messages when values are adjusted,
    /// helping users understand how their configuration was interpreted.
    fn normalize(&mut self) -> Result<(), Error> {
        match self.threads {
            0 => {
                tracing::info!("Thread configuration is zero, using the number of logical CPUs: {}.", *LOGICAL_CPUS);

                self.threads = *LOGICAL_CPUS;
            }
            _ => {
                tracing::debug!("Configuration specifies {} threads.", self.threads);
            }
        }

        match self.stack_size {
            0 => {
                tracing::info!(
                    "Stack size configuration is zero, using the maximum size of {} bytes.",
                    MAXIMUM_STACK_SIZE
                );

                self.stack_size = MAXIMUM_STACK_SIZE;
            }
            s if s > MAXIMUM_STACK_SIZE => {
                tracing::warn!(
                    "Stack size configuration is too large, reducing to maximum size of {} bytes.",
                    MAXIMUM_STACK_SIZE
                );

                self.stack_size = MAXIMUM_STACK_SIZE;
            }
            s if s < MINIMUM_STACK_SIZE => {
                tracing::warn!(
                    "Stack size configuration is too small, increasing to minimum size of {} bytes.",
                    MINIMUM_STACK_SIZE
                );

                self.stack_size = MINIMUM_STACK_SIZE;
            }
            _ => {
                tracing::debug!("Configuration specifies a stack size of {} bytes.", self.stack_size);
            }
        }

        self.source.normalize()?;

        for (name, host) in &mut self.extension_hosts {
            host.normalize(name, &self.source.workspace).map_err(Error::InvalidExtensionHostConfiguration)?;
        }
        self.server.normalize(&self.source.workspace).map_err(Error::InvalidServerConfiguration)?;

        Ok(())
    }
}

impl Configuration {
    /// Reads the code of each enabled extension host, spec section 5. The project runs a host's file and each PHP# file
    /// of its code folder, which the host's file requires, so each is a source of the analysis whatever `excludes` or
    /// `[source] paths` say: its calls are uses, and its issues report as any source's do, and a PHP# one compiles for
    /// the hosts before they start. The linter, the formatter and the guard leave them out. A host's code finds the
    /// analysis SDK, `Sharp.Analysis`, in the standard library.
    fn read_hosts_code(&mut self) {
        if !self.extension_hosts.values().any(|host| host.enabled) {
            return;
        }

        let workspace = self.source.workspace.clone();
        let files: Vec<String> = self
            .extension_hosts
            .iter()
            .filter(|(_, host)| host.enabled)
            .flat_map(|(name, host)| {
                let file = host.directory().join(&host.file);
                let sharp = crate::extensions::host_source_files(name, host)
                    .into_iter()
                    .filter(|code| code.extension().is_some_and(|extension| extension == "sharp"));
                file.is_file().then_some(file).into_iter().chain(sharp).collect::<Vec<_>>()
            })
            .filter_map(|file| Some(file.strip_prefix(&workspace).ok()?.to_string_lossy().replace('\\', "/")))
            .collect();
        for file in files {
            self.source.excludes.retain(|excluded| excluded.trim_start_matches("./") != file);
            // A host's folder may keep its rules' fixtures under an exclude, which are no code of the host.
            let excluded = self.source.excludes.iter().any(|excluded| {
                let excluded = excluded.trim_start_matches("./").trim_end_matches('/');
                file.starts_with(&format!("{excluded}/"))
            });
            if excluded {
                continue;
            }
            let covered = self.source.paths.iter().any(|path| {
                let path = path.trim_start_matches("./").trim_end_matches('/');
                path.is_empty() || path == "." || file == path || file.starts_with(&format!("{path}/"))
            });
            if !covered {
                self.source.paths.push(file.clone());
            }
            self.host_files.push(file);
        }
    }
}

/// The standard library that ships with the running `sharp`, as a release lays it out: `library/`, its sources, codex
/// and compiled files, beside `library-code/` in `libexec/sharp/`, or beside the `sharp` of a build, where
/// `sharp/bin/build-mago` writes it, which a test binary in the profile's `deps` reads too, as the engine reads its
/// `library-code`. None when neither holds one.
pub fn standard_library_folder() -> Option<PathBuf> {
    let executable = std::env::current_exe().and_then(std::fs::canonicalize).ok()?;
    let folder = executable.parent()?;
    let folder = if folder.file_name().is_some_and(|name| name == "deps") { folder.parent()? } else { folder };
    [folder.join("library"), folder.parent()?.join("libexec/sharp/library")]
        .into_iter()
        .find(|library| library.join("composer.json").is_file())
        .and_then(|library| std::fs::canonicalize(library).ok())
}

#[cfg(all(test, not(target_os = "windows")))]
mod tests {
    use core::str;
    use std::fs;

    use pretty_assertions::assert_eq;

    use super::*;

    /// The environment of `variables`, each a name and its value.
    fn environment(variables: &[(&str, &Path)]) -> Environment {
        variables.iter().map(|(name, value)| (OsString::from(name), value.as_os_str().to_owned())).collect()
    }

    /// A new, empty folder of its own, kept while the first value lives, and its path.
    fn folder() -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().to_path_buf();

        (folder, path)
    }

    fn load_config(workspace_path: Option<PathBuf>) -> Configuration {
        let (_home, home) = folder();

        Configuration::load(
            CliOverrides { workspace: workspace_path, ..Default::default() },
            environment(&[("HOME", &home)]),
        )
        .unwrap()
    }

    #[test]
    fn test_take_defaults() {
        let (_workspace_path, workspace_path) = folder();

        let config = load_config(Some(workspace_path));

        assert_eq!(config.threads, *LOGICAL_CPUS)
    }

    /// The configuration of a project whose `composer.json` holds `manifest`, in `directory`, loaded with no
    /// environment but a cache folder, where a project with an extension host has sharp write the SDK its analysis
    /// reads.
    fn load_manifest(directory: &Path, manifest: &str, no_extensions: bool) -> Result<Configuration, Error> {
        fs::write(directory.join("composer.json"), manifest).unwrap();
        let cache = std::env::temp_dir().join("mago-config-tests-cache");
        Configuration::load(
            CliOverrides { workspace: Some(directory.to_path_buf()), no_extensions, ..Default::default() },
            environment(&[("XDG_CACHE_HOME", &cache)]),
        )
    }

    /// The configuration of a project whose `composer.json`'s `extra.sharp` is `sharp`.
    fn load_sharp(directory: &Path, sharp: &str) -> Result<Configuration, Error> {
        load_manifest(directory, &format!("{{\"extra\": {{\"sharp\": {sharp}}}}}"), false)
    }

    #[test]
    fn extension_hosts_resolve_from_the_project_folder() {
        let (_directory, directory) = folder();

        let configuration = load_sharp(
            &directory,
            r#"{"extension-hosts": {"php": {"file": "vendor/acme/host.php", "request-timeout-ms": 1234,
                "environment": {"APP_ENV": "test"}, "ini": {"memory_limit": "2G"}}}}"#,
        )
        .unwrap();
        let host = &configuration.extension_hosts["php"];
        let directory = directory.canonicalize().unwrap();

        assert_eq!(host.directory(), directory);
        assert_eq!(
            host.host_file("php"),
            mago_extension::HostFile {
                name: "php".to_owned(),
                file: directory.join("vendor/acme/host.php"),
                deadline: std::time::Duration::from_millis(1234),
                backstop: std::time::Duration::from_millis(12340),
                environment: [("APP_ENV".to_owned(), "test".to_owned())].into(),
                ini: [("memory_limit".to_owned(), "2G".to_owned())].into(),
            }
        );
    }

    #[test]
    fn enabled_extension_host_requires_a_file() {
        let (_directory, directory) = folder();

        for no_extensions in [false, true] {
            let error =
                load_manifest(&directory, r#"{"extra": {"sharp": {"extension-hosts": {"php": {}}}}}"#, no_extensions)
                    .expect_err("enabled extension without a file should fail, under --no-extensions too");

            assert!(matches!(error, Error::InvalidExtensionHostConfiguration(_)));
            assert!(
                error
                    .to_string()
                    .contains("extension host `php` must name the PHP file that registers its worker in `file`")
            );
        }
    }

    #[test]
    fn disabled_extension_host_may_omit_its_file() {
        let (_directory, directory) = folder();

        let configuration = load_sharp(&directory, r#"{"extension-hosts": {"php": {"enabled": false}}}"#).unwrap();

        assert!(!configuration.extension_hosts["php"].enabled);
    }

    /// A configuration that starts a host with `command`, as before hosts ran inside mago, fails to load naming the
    /// option, so its upgrade step is plain.
    #[test]
    fn an_extension_host_that_sets_a_command_fails_to_load_naming_it() {
        let (_directory, directory) = folder();

        let error = load_sharp(&directory, r#"{"extension-hosts": {"php": {"command": ["php", "worker.php"]}}}"#)
            .expect_err("a host with a command should fail to load");

        assert!(error.to_string().contains("unknown field `command`"), "{error}");
    }

    #[test]
    fn a_misspelled_server_key_is_refused() {
        let (_directory, directory) = folder();

        let error = load_sharp(&directory, r#"{"server": {"listn": "127.0.0.1:9000"}}"#)
            .expect_err("a misspelled server key should fail to load");

        assert!(error.to_string().contains("unknown field `listn`"), "{error}");
    }

    #[test]
    fn a_server_limit_of_zero_is_refused() {
        let (_directory, directory) = folder();

        let error = load_sharp(&directory, r#"{"server": {"min-request-body-data-rate": 0}}"#)
            .expect_err("a server limit of 0 should fail to load");

        assert!(matches!(error, Error::InvalidServerConfiguration(_)), "{error:?}");
        assert_eq!(error.to_string(), "server `min-request-body-data-rate` must be greater than zero");
    }

    #[test]
    fn a_known_proxy_that_is_not_an_address_is_refused_naming_its_key_and_value() {
        let (_directory, directory) = folder();

        let error = load_sharp(&directory, r#"{"server": {"known-proxies": ["not-an-address"]}}"#)
            .expect_err("a known proxy that is no address should fail to load");

        assert!(matches!(error, Error::InvalidServerConfiguration(_)), "{error:?}");
        let message = error.to_string();
        assert!(message.contains("known-proxies") && message.contains("not-an-address"), "{message}");
    }

    #[test]
    fn a_known_network_that_is_not_in_cidr_form_is_refused_naming_its_key_and_value() {
        let (_directory, directory) = folder();

        let error = load_sharp(&directory, r#"{"server": {"known-networks": ["10.0.0.0/33"]}}"#)
            .expect_err("a known network of a prefix past its family should fail to load");

        let message = error.to_string();
        assert!(message.contains("known-networks") && message.contains("10.0.0.0/33"), "{message}");
    }

    #[test]
    fn a_heap_hard_limit_of_zero_is_refused() {
        let (_directory, directory) = folder();

        let error = load_sharp(&directory, r#"{"server": {"heap-hard-limit": 0}}"#)
            .expect_err("a heap hard limit of 0 should fail to load");

        assert_eq!(error.to_string(), "server `heap-hard-limit` must be greater than zero");
    }

    #[test]
    fn a_certificate_table_without_a_key_path_is_refused() {
        let (_directory, directory) = folder();

        let error = load_sharp(&directory, r#"{"server": {"certificate": {"path": "certs/site.pem"}}}"#)
            .expect_err("a certificate table without a key path should fail to load");

        assert!(error.to_string().contains("key-path"), "{error}");
    }

    /// The sources are `autoload`'s folders and files, less `exclude-from-classmap`, the tests are `autoload-dev`'s, and
    /// the PHP version is the lowest `require.php` allows.
    #[test]
    fn the_sources_and_the_php_version_are_composer_json_s() {
        let (_directory, directory) = folder();
        for path in ["vendor", "app", "lib", "more", "legacy", "tests"] {
            fs::create_dir(directory.join(path)).unwrap();
        }
        fs::write(directory.join("helpers.php"), "<?php\n").unwrap();

        let configuration = load_manifest(
            &directory,
            r#"{"require": {"php": "^8.3"}, "autoload": {"psr-4": {"App\\": "app/", "Lib\\": ["lib/", "more/"]},
                "classmap": ["legacy/"], "files": ["helpers.php"], "exclude-from-classmap": ["legacy/old/"]},
                "autoload-dev": {"psr-4": {"Tests\\": "tests/"}}}"#,
            false,
        )
        .unwrap();

        assert_eq!(configuration.php_version, "8.3".parse().unwrap());
        assert_eq!(configuration.source.paths, ["app", "lib", "more", "legacy", "helpers.php"]);
        assert_eq!(configuration.test_paths, ["tests"]);
        assert_eq!(configuration.source.includes[0], "vendor");
        assert_eq!(
            configuration.source.excludes,
            [
                "legacy/old/",
                "vendor/heyjordanparker/php-sharp-composer",
                "vendor/heyjordanparker/mago-sharp/composer/bin/*/bin/library/**"
            ]
        );
    }

    /// A class map of the project's own folder holds the vendor folder, which stays code the sources call, as Composer's
    /// class map leaves it out.
    #[test]
    fn a_class_map_of_the_project_folder_calls_the_vendor_folder() {
        let (_directory, directory) = folder();
        fs::create_dir(directory.join("vendor")).unwrap();

        let configuration = load_manifest(&directory, r#"{"autoload": {"classmap": ["./"]}}"#, false).unwrap();

        assert_eq!(configuration.source.paths, ["."]);
        assert_eq!(configuration.source.includes[0], "vendor");
    }

    /// A project whose `composer.json` names no source builds the project shape: `app` and `tests`, with `vendor`.
    #[test]
    fn a_project_with_no_autoload_builds_app_and_tests_tests() {
        let (_directory, directory) = folder();
        for path in ["vendor", "app", "tests"] {
            fs::create_dir(directory.join(path)).unwrap();
        }

        let configuration = load_manifest(&directory, "{}", false).unwrap();

        assert_eq!(configuration.source.paths, ["app"]);
        assert_eq!(configuration.test_paths, ["tests"]);
        assert_eq!(configuration.source.includes[0], "vendor");
    }

    /// The configuration of the project whose `sharp.toml` holds `toml`, and whose `composer.json` holds `composer`
    /// when it has one, in `directory`, with `app` and `tests` folders.
    fn load_sharp_toml(directory: &Path, toml: &str, composer: Option<&str>) -> Result<Configuration, Error> {
        for path in ["app", "tests"] {
            fs::create_dir_all(directory.join(path)).unwrap();
        }
        fs::write(directory.join("sharp.toml"), toml).unwrap();
        if let Some(composer) = composer {
            fs::write(directory.join("composer.json"), composer).unwrap();
        }
        let cache = std::env::temp_dir().join("mago-config-tests-cache");

        Configuration::load(
            CliOverrides { workspace: Some(directory.to_path_buf()), ..Default::default() },
            environment(&[("XDG_CACHE_HOME", &cache)]),
        )
    }

    /// A project's `sharp.toml` holds its settings: the sources are `app/` and the tests `tests/` with no map, and
    /// `exclude`, `[server]` and `[extension-hosts.<name>]` are the ones `composer.json` held.
    #[test]
    fn a_sharp_toml_holds_the_settings_of_the_project() {
        let (_directory, directory) = folder();

        let configuration = load_sharp_toml(
            &directory,
            r#"[workspace]
name = "acme/shop-api"
version = "1.2.0"
namespace = "Acme.Shop"
exclude = ["app/Generated/"]

[server]
listen = "127.0.0.1:9000"

[extension-hosts.php]
enabled = false
"#,
            Some(r#"{"require": {"php": "^8.4"}}"#),
        )
        .unwrap();

        assert_eq!(configuration.source.paths, ["app"]);
        assert_eq!(configuration.test_paths, ["tests"]);
        assert_eq!(configuration.source.excludes[0], "app/Generated/");
        assert_eq!(configuration.server.listen, "127.0.0.1:9000");
        assert!(!configuration.extension_hosts["php"].enabled);
        assert_eq!(configuration.php_version, "8.4".parse().unwrap());
    }

    /// A key a `sharp.toml` table doesn't take is a compile error that names the keys the table takes.
    #[test]
    fn a_sharp_toml_key_its_table_does_not_take_is_refused_with_the_keys_the_table_takes() {
        let (_directory, directory) = folder();

        let error = load_sharp_toml(
            &directory,
            "[workspace]\nname = \"acme/shop\"\nnamespace = \"Acme\"\nmembers = [\"app\"]\n",
            None,
        )
        .unwrap_err();

        let message = error.to_string();
        assert!(message.contains("members"), "{message}");
        assert!(message.contains("name, version, namespace, exclude"), "{message}");
    }

    /// A table `sharp.toml` doesn't take is refused, naming the tables it takes, as `[lints]` is until a slice gives it a
    /// key.
    #[test]
    fn a_sharp_toml_table_it_does_not_take_is_refused_with_the_tables_it_takes() {
        let (_directory, directory) = folder();

        let error =
            load_sharp_toml(&directory, "[workspace]\nname = \"acme/shop\"\nnamespace = \"Acme\"\n\n[lints]\n", None)
                .unwrap_err();

        let message = error.to_string();
        assert!(message.contains("lints"), "{message}");
        assert!(message.contains("workspace, server, extension-hosts"), "{message}");
    }

    /// A `composer.json` beside a `sharp.toml` keeps what Composer installs and the `autoload` Laravel reads, and refuses
    /// each other key `sharp.toml` replaced, naming the table that replaces it.
    #[test]
    fn a_composer_json_beside_a_sharp_toml_keeps_only_what_composer_installs() {
        let (_directory, directory) = folder();
        let toml = "[workspace]\nname = \"acme/shop\"\nnamespace = \"Acme\"\n";

        let autoload = r#"{"autoload": {"psr-4": {"App\\": "app/"}}}"#;
        assert!(load_sharp_toml(&directory, toml, Some(autoload)).is_ok());

        let error = load_sharp_toml(&directory, toml, Some(r#"{"name": "acme/shop"}"#)).unwrap_err();
        assert!(error.to_string().contains("[workspace] name"), "{error}");

        let error = load_sharp_toml(&directory, toml, Some(r#"{"extra": {"sharp": {"server": {}}}}"#)).unwrap_err();
        assert!(error.to_string().contains("[server]"), "{error}");

        let kept = r#"{"require": {"heyjordanparker/php-sharp-composer": "0.24.0"}, "require-dev": {"a/b": "1"}}"#;
        assert!(load_sharp_toml(&directory, toml, Some(kept)).is_ok());
    }
}

/// Auto-detect the editor URL template from environment hints.
///
/// Checks terminal environment variables to determine which editor is running,
/// and returns the appropriate URL template for clickable file paths.
fn detect_editor_url(environment: &Environment) -> Option<String> {
    if let Some(bundle_id) = variable(environment, "__CFBundleIdentifier") {
        let url = match bundle_id {
            "com.jetbrains.PhpStorm" | "com.jetbrains.PhpStorm-EAP" => {
                "phpstorm://open?file=%file%&line=%line%&column=%column%"
            }
            "com.jetbrains.intellij" | "com.jetbrains.intellij.ce" => {
                "idea://open?file=%file%&line=%line%&column=%column%"
            }
            "com.jetbrains.WebStorm" | "com.jetbrains.WebStorm-EAP" => {
                "webstorm://open?file=%file%&line=%line%&column=%column%"
            }
            "dev.zed.Zed" | "dev.zed.Zed-Preview" => "zed://file/%file%:%line%:%column%",
            "com.microsoft.VSCode" => "vscode://file/%file%:%line%:%column%",
            "com.microsoft.VSCodeInsiders" => "vscode-insiders://file/%file%:%line%:%column%",
            "com.sublimetext.4" | "com.sublimetext.3" => "subl://open?url=file://%file%&line=%line%&column=%column%",
            _ => return None,
        };

        tracing::debug!("Auto-detected editor URL from __CFBundleIdentifier={bundle_id}");

        return Some(url.to_string());
    }

    if let Some(term_program) = variable(environment, "TERM_PROGRAM") {
        let url = match term_program {
            "vscode" => "vscode://file/%file%:%line%:%column%",
            "zed" => "zed://file/%file%:%line%:%column%",
            _ => return None,
        };

        tracing::debug!("Auto-detected editor URL from TERM_PROGRAM={term_program}");

        return Some(url.to_string());
    }

    None
}

/// Parse a boolean from an env var. Accepts: 1/0, true/false, yes/no, on/off (any case).
fn parse_bool(s: &str) -> Result<bool, std::io::Error> {
    let trimmed = s.trim();
    if trimmed == "1"
        || trimmed.eq_ignore_ascii_case("true")
        || trimmed.eq_ignore_ascii_case("yes")
        || trimmed.eq_ignore_ascii_case("on")
    {
        return Ok(true);
    }

    if trimmed.is_empty()
        || trimmed == "0"
        || trimmed.eq_ignore_ascii_case("false")
        || trimmed.eq_ignore_ascii_case("no")
        || trimmed.eq_ignore_ascii_case("off")
    {
        return Ok(false);
    }

    Err(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("invalid boolean: `{s}`")))
}

/// The lowest PHP version the constraint `constraint` of `require.php` allows, as `8.4` for `^8.4` or `>=8.4.1`.
fn lowest_php_version(constraint: &str) -> Option<PHPVersion> {
    let start = constraint.find(|c: char| c.is_ascii_digit())?;
    let version: String = constraint[start..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let mut parts = version.split('.').filter(|part| !part.is_empty());
    let major = parts.next()?;
    let minor = parts.next().unwrap_or("0");

    format!("{major}.{minor}").parse().ok()
}

/// The file that holds the project in `workspace`: its `sharp.toml`, or its `composer.json` when it has none.
fn project_file(workspace: &Path) -> PathBuf {
    let sharp_toml = workspace.join(mago_database::project::FILE);

    if sharp_toml.is_file() { sharp_toml } else { workspace.join("composer.json") }
}

/// The project's manifest in `workspace`: the one its `sharp.toml` and the `composer.json` beside it make, or its
/// `composer.json`, or an empty object when it has neither.
fn read_manifest(workspace: &Path) -> Result<Value, Error> {
    let sharp_toml = mago_database::project::read_sharp_toml(workspace).map_err(|error| Error::ParseConfigFile {
        path: workspace.join(mago_database::project::FILE),
        source: error.into(),
    })?;
    if let Some(manifest) = sharp_toml {
        return Ok(manifest);
    }

    match std::fs::read(workspace.join("composer.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(Error::ParsingComposerJson),
        Err(_) => Ok(Value::Object(serde_json::Map::new())),
    }
}

/// The settings of the project's `mago.toml` in `workspace`, with its text, or none when it has none.
fn read_mago_toml(workspace: &Path) -> Result<Option<(toml::Table, String)>, Error> {
    let file = workspace.join(format!("{CONFIGURATION_FILE_NAME}.toml"));
    let Ok(content) = std::fs::read_to_string(&file) else {
        return Ok(None);
    };

    content
        .parse()
        .map(|table| Some((table, content)))
        .map_err(|e| Error::ParseConfigFile { path: file, source: Box::new(e) })
}

/// The refusal of the first key `table`, a `mago.toml` whose text is `content`, holds that this release no longer
/// reads: the key, its line, and what replaces it. None when it holds none.
fn deleted_key(table: &toml::Table, content: &str) -> Option<String> {
    const TOOLS: [&str; 4] = ["analyzer", "linter", "formatter", "guard"];
    let mut found: Option<(String, Option<&str>, &str)> = None;
    for (name, value) in table {
        let replaced = match name.as_str() {
            "version" | "version-drift-fail-level" => Some("composer.lock pins the release"),
            "extends" => Some("move its settings into this project's composer.json"),
            _ => None,
        };
        if let Some(replaced) = replaced {
            found = Some((name.clone(), None, replaced));
            break;
        }
        let Some(section) = value.as_table() else {
            continue;
        };
        for key in section.keys() {
            let replaced = match (name.as_str(), key.as_str()) {
                ("analyzer", "ignore") => Some("fix the code it silenced"),
                ("analyzer", "plugins" | "disable-default-plugins") => Some("every plugin runs"),
                ("analyzer", "minimum-fail-level") => Some("every error fails the build"),
                (tool, "excludes") if TOOLS.contains(&tool) => {
                    Some("list what the project leaves out in composer.json's autoload.exclude-from-classmap")
                }
                ("source", "patches") => Some("fix the package's types in the package"),
                ("source", "extensions") => Some("PHP# reads every .php, .sharp and .sharphtml file of the sources"),
                _ => None,
            };
            if let Some(replaced) = replaced {
                found = Some((key.clone(), Some(name.as_str()), replaced));
                break;
            }
        }
        if found.is_some() {
            break;
        }
    }
    let (key, section, replaced) = found?;
    let mut current: Option<&str> = None;
    let line = content.lines().enumerate().find_map(|(number, text)| {
        let text = text.trim();
        if let Some(header) = text.strip_prefix('[').and_then(|rest| rest.split(']').next()) {
            current = Some(header.trim());
            return None;
        }
        let written = text.split('=').next().unwrap_or_default().trim();
        (written == key && current == section).then_some(number + 1)
    })?;
    let written = section.map_or_else(|| key.clone(), |section| format!("[{section}] {key}"));

    Some(format!("mago.toml line {line}: {written} is no longer read. Delete it: {replaced}."))
}

/// Where the `mago.toml` setting `name`, whose value is `value`, moves, or why it has no place in `composer.json`.
fn setting_line(name: &str, value: &toml::Value) -> String {
    match name {
        "server" => "Move [server] to composer.json's extra.sharp.server.".to_owned(),
        "extension-hosts" => "Move extension-hosts to composer.json's extra.sharp.extension-hosts.".to_owned(),
        "php-version" => "Move php-version to composer.json's require.php.".to_owned(),
        "source" => "Move source to composer.json's autoload.psr-4.".to_owned(),
        "version" | "version-drift-fail-level" => {
            "PHP# reads the project's pin from composer.lock's heyjordanparker/php-sharp-composer.".to_owned()
        }
        "threads" => "Set threads with --threads or MAGO_THREADS.".to_owned(),
        "allow-unsupported-php-version" => {
            "Set allow-unsupported-php-version with --allow-unsupported-php-version or MAGO_ALLOW_UNSUPPORTED_PHP_VERSION."
                .to_owned()
        }
        "no-version-check" => "Set no-version-check with --no-version-check or MAGO_NO_VERSION_CHECK.".to_owned(),
        "stack-size" => "Set stack-size with MAGO_STACK_SIZE.".to_owned(),
        "editor-url" => "Set editor-url with MAGO_EDITOR_URL.".to_owned(),
        _ if value.get("excludes").is_some() => {
            "Move excludes to composer.json's autoload.exclude-from-classmap.".to_owned()
        }
        name => format!("PHP# has no {name} setting: every rule runs."),
    }
}

/// Moves the `mago.toml` in `workspace` into its `sharp.toml`, or into its `composer.json` when it has none, as
/// `sharp format` does once. Into `sharp.toml` go `[server]`, `extension-hosts` and `[source]`'s excludes. Into
/// `composer.json` go `php-version`, to `require.php`, unless that names one, `[source]`'s paths to `autoload.classmap` and its excludes to
/// `autoload.exclude-from-classmap`, and `[server]` and `extension-hosts` to `extra.sharp`, then deletes `mago.toml`.
/// Gives a line for each setting it dropped, naming it, and none when the project has no `mago.toml`.
///
/// # Errors
///
/// Returns the error of reading or parsing either file, of writing `composer.json`, or of deleting `mago.toml`.
pub fn move_mago_toml(workspace: &Path) -> Result<Vec<String>, Error> {
    let Some((table, _)) = read_mago_toml(workspace)? else {
        return Ok(Vec::new());
    };
    let dropped = match std::fs::read_to_string(workspace.join(mago_database::project::FILE)) {
        Ok(text) => {
            let (text, dropped) = moved_sharp_toml(&table, &text)?;
            std::fs::write(workspace.join(mago_database::project::FILE), text).map_err(Error::WritingConfiguration)?;
            dropped
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let (manifest, dropped) = moved_manifest(workspace, &table, read_manifest(workspace)?)?;
            std::fs::write(
                workspace.join("composer.json"),
                serde_json::to_string_pretty(&manifest).map_err(Error::Json)? + "\n",
            )
            .map_err(Error::ReadingComposerJson)?;
            dropped
        }
        Err(error) => return Err(Error::WritingConfiguration(error)),
    };
    let file = workspace.join(format!("{CONFIGURATION_FILE_NAME}.toml"));
    std::fs::remove_file(&file).map_err(|e| Error::ReadConfigFile { path: file, source: e })?;

    Ok(dropped)
}

/// `text`, the project's `sharp.toml`, with the settings `table` of its `mago.toml` moved in, as [`move_mago_toml`]
/// writes it, and a line for each setting it drops, naming it.
fn moved_sharp_toml(table: &toml::Table, text: &str) -> Result<(String, Vec<String>), Error> {
    let file = mago_database::project::FILE;
    let unread = |error: String| Error::SharpToml(format!("Failed to parse {file}: {error}"));
    let mut document: DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| unread(error.to_string()))?;
    let mut dropped = Vec::new();
    for (name, value) in table {
        match name.as_str() {
            "server" | "extension-hosts" => {
                if document.contains_key(name) {
                    dropped.push(format!("Dropped [{name}] from mago.toml: {file} already has one."));
                    continue;
                }
                let written = toml::to_string(&toml::Table::from_iter([(name.clone(), value.clone())]))
                    .map_err(|error| unread(error.to_string()))?;
                let written: DocumentMut =
                    written.parse().map_err(|error: toml_edit::TomlError| unread(error.to_string()))?;
                if let Some(moved) = written.get(name) {
                    document.insert(name, moved.clone());
                }
            }
            "source" => {
                for (key, entries) in value.as_table().into_iter().flatten() {
                    let paths = entries.as_array().into_iter().flatten().filter_map(toml::Value::as_str);
                    match key.as_str() {
                        "paths" => {
                            let in_shape = |path: &&str| {
                                let path = path.trim_end_matches('/');

                                ["app", "tests"].iter().any(|folder| Path::new(path).starts_with(folder))
                            };
                            dropped.extend(paths.filter(|path| !in_shape(path)).map(|path| {
                                format!("Dropped {path} from mago.toml's source paths. PHP# compiles app/ and tests/.")
                            }));
                        }
                        "excludes" => {
                            let Some(workspace) = document.get_mut("workspace").and_then(Item::as_table_like_mut)
                            else {
                                return Err(unread("it needs a [workspace] table".to_owned()));
                            };
                            let excluded = workspace.entry("exclude").or_insert(toml_edit::value(Array::new()));
                            let Some(excluded) = excluded.as_array_mut() else {
                                return Err(unread("[workspace] exclude is a list of paths".to_owned()));
                            };
                            for path in paths {
                                if !excluded.iter().any(|held| held.as_str() == Some(path)) {
                                    excluded.push(path);
                                }
                            }
                        }
                        "includes" if entries.as_array().is_some_and(|_| paths.clone().all(|path| path == "vendor")) => {}
                        key => dropped.push(format!(
                            "Dropped source.{key} from mago.toml. Code from outside the project comes through a package."
                        )),
                    }
                }
            }
            "php-version" => dropped.push(format!("Dropped php-version from mago.toml: {file} has no key for it.")),
            "version" | "version-drift-fail-level" => dropped.push(format!(
                "Dropped {name} from mago.toml. PHP# reads the project's pin from {file}'s requires-sharp."
            )),
            name => dropped.push(format!("Dropped {name} from mago.toml. {}", setting_line(name, value))),
        }
    }

    Ok((document.to_string(), dropped))
}

/// `manifest`, the project's `composer.json`, with the settings `table` of its `mago.toml` in `workspace` moved in, as
/// [`move_mago_toml`] writes it, and a line for each setting it drops, naming it.
fn moved_manifest(workspace: &Path, table: &toml::Table, mut manifest: Value) -> Result<(Value, Vec<String>), Error> {
    let json = |value: &toml::Value| serde_json::to_value(value).map_err(Error::Json);
    let mut dropped = Vec::new();
    for (name, value) in table {
        match name.as_str() {
            "php-version" => {
                if manifest.pointer("/require/php").is_none() {
                    manifest["require"]["php"] = Value::String(format!("^{}", value.as_str().unwrap_or_default()));
                }
            }
            "server" | "extension-hosts" => manifest["extra"]["sharp"][name.as_str()] = json(value)?,
            "source" => {
                for (key, entries) in value.as_table().into_iter().flatten() {
                    let paths: Vec<&str> =
                        entries.as_array().into_iter().flatten().filter_map(toml::Value::as_str).collect();
                    match key.as_str() {
                        "paths" => {
                            for path in paths {
                                if path.contains('*') {
                                    dropped.push(format!(
                                        "Dropped the glob {path} from mago.toml's source paths. List its files in composer.json's autoload.classmap."
                                    ));
                                    continue;
                                }
                                let entry = if workspace.join(path).is_dir() {
                                    format!("{}/", path.trim_end_matches('/'))
                                } else {
                                    path.to_owned()
                                };
                                push_unique(&mut manifest["autoload"]["classmap"], entry);
                            }
                        }
                        "excludes" => {
                            for path in paths {
                                push_unique(&mut manifest["autoload"]["exclude-from-classmap"], path.to_owned());
                            }
                        }
                        "includes" if paths.iter().all(|path| *path == "vendor") => {}
                        key => dropped.push(format!(
                            "Dropped source.{key} from mago.toml. Code from outside the project comes through Composer's vendor folder."
                        )),
                    }
                }
            }
            name => dropped.push(format!("Dropped {name} from mago.toml. {}", setting_line(name, value))),
        }
    }

    Ok((manifest, dropped))
}

/// Appends `entry` to the array `list`, which it makes when `list` holds none, unless the array holds it.
fn push_unique(list: &mut Value, entry: String) {
    if !list.is_array() {
        *list = Value::Array(Vec::new());
    }
    if let Some(entries) = list.as_array_mut()
        && !entries.iter().any(|held| held.as_str() == Some(&entry))
    {
        entries.push(Value::String(entry));
    }
}
