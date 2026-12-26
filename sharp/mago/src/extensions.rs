use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::Weak;
use std::time::Instant;

use mago_database::clock::apart_and_waited;
use mago_analyzer::external::ExternalAnalyzer;
use mago_analyzer::external::ExternalAnalyzerError;
use mago_analyzer::external::ExternalAnalyzerHandle;
use mago_extension::Hosts;
use mago_extension::hosts::Reads;
use mago_extension_api::ExtensionHost;
use mago_extension_api::WorkerError;
use mago_linter::external::ExternalLintError;
use mago_linter::external::ExternalLinter;
use mago_php_version::PHPVersion;

use crate::config::Environment;
use crate::config::extension::ExtensionHostConfiguration;

/// The hosts this process runs for each configuration, while a linter or an analyzer holds them.
type Running = Vec<(BTreeMap<String, ExtensionHostConfiguration>, Weak<Hosts>)>;

static RUNNING: Mutex<Running> = Mutex::new(Vec::new());

/// What the hosts running for `extension_hosts` read from outside the engine since they started, or none when no hosts
/// run for that configuration.
pub(crate) fn host_reads(extension_hosts: &BTreeMap<String, ExtensionHostConfiguration>) -> Option<Reads> {
    let running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    let (_, hosts) = running.iter().find(|(configuration, _)| configuration == extension_hosts)?;

    Some(hosts.upgrade()?.reads())
}

/// The folder that holds the code of the extension host `name`, as a package is its folder: the folder of its file, or
/// none for a host whose file sits in the folder of the configuration, or above it, since that folder holds the project.
pub(crate) fn host_code_folder(name: &str, host: &ExtensionHostConfiguration) -> Option<PathBuf> {
    let file = host.host_file(name).file;

    file.parent().filter(|folder| !host.directory().starts_with(folder)).map(Path::to_path_buf)
}

/// Each file of the code of the extension host `name`, in path order: its file, and every PHP and PHP# file under its
/// [`host_code_folder`], hidden folders left out.
pub(crate) fn host_source_files(name: &str, host: &ExtensionHostConfiguration) -> Vec<PathBuf> {
    let mut files = vec![host.host_file(name).file];
    if let Some(folder) = host_code_folder(name, host) {
        files_under(&folder, &mut files);
    }
    files.sort();
    files.dedup();

    files
}

/// Whether `path` names a PHP or PHP# file.
pub(crate) fn is_code_file(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "php" || extension == "sharp")
}

/// Appends to `files` each PHP and PHP# file under `folder`, folders inside it too, but not a folder whose name starts
/// with a dot.
fn files_under(folder: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let (path, Ok(kind)) = (entry.path(), entry.file_type()) else {
            continue;
        };
        if kind.is_dir() {
            if !entry.file_name().as_encoded_bytes().starts_with(b".") {
                files_under(&path, files);
            }
        } else if kind.is_file() && is_code_file(&path) {
            files.push(path);
        }
    }
}

/// Each host of `hosts`, as the analyzer and the linter call it.
fn boxed(hosts: &Arc<Hosts>) -> Vec<Box<dyn ExtensionHost>> {
    hosts.hosts().into_iter().map(|host| Box::new(host) as Box<dyn ExtensionHost>).collect()
}

/// Each enabled host of `extension_hosts`, or none when no host is enabled, with mago's SDK in the cache folder
/// `environment` names. A linter and an analyzer of one configuration share its hosts, since each thread runs one
/// interpreter, so the hosts start once while either holds them, and stop, running their worker reducers, once neither
/// does.
fn hosts(
    extension_hosts: &BTreeMap<String, ExtensionHostConfiguration>,
    environment: &Environment,
) -> Result<Option<Vec<Box<dyn ExtensionHost>>>, WorkerError> {
    let enabled: Vec<_> = extension_hosts.iter().filter(|(_, host)| host.enabled).collect();
    let Some((_, first)) = enabled.first() else {
        return Ok(None);
    };

    let mut running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    running.retain(|(_, hosts)| hosts.strong_count() > 0);
    if let Some((_, hosts)) = running.iter().find(|(configuration, _)| configuration == extension_hosts)
        && let Some(hosts) = hosts.upgrade()
    {
        return Ok(Some(boxed(&hosts)));
    }

    let cache = mago_sharp_lean::cache_root(environment).map_err(WorkerError::Sdk)?.join("sdk");
    let files = enabled.iter().map(|(name, host)| host.host_file(name)).collect();
    let library = crate::config::standard_library_folder().map(|library| library.join("autoload.php"));
    let autoload = mago_database::loader::vendor_folder(first.directory()).join("autoload.php");
    let hosts =
        Hosts::new(files, first.directory().to_path_buf(), &cache, library, autoload.is_file().then_some(autoload))?;
    running.push((extension_hosts.clone(), Arc::downgrade(&hosts)));

    Ok(Some(boxed(&hosts)))
}

/// Starts every enabled extension host, with mago's SDK in the cache folder `environment` names, and validates its
/// linter registration.
pub(crate) fn initialize_external_linter(
    extension_hosts: &BTreeMap<String, ExtensionHostConfiguration>,
    php_version: PHPVersion,
    environment: &Environment,
) -> Result<Option<ExternalLinter>, ExternalLintError> {
    let trace_start = tracing::enabled!(tracing::Level::TRACE).then(Instant::now);
    let Some(hosts) = hosts(extension_hosts, environment)? else {
        tracing::trace!("No external linter hosts are enabled.");
        return Ok(None);
    };

    let linter = ExternalLinter::initialize(hosts, php_version)?;
    if let Some(start) = trace_start {
        tracing::trace!(
            extensions = linter.extensions().len(),
            rules = linter.extensions().iter().map(|extension| extension.rules.len()).sum::<usize>(),
            elapsed = ?start.elapsed(),
            "External linter hosts initialized."
        );
    }

    Ok(Some(linter))
}

/// Starts every enabled extension host, with mago's SDK in the cache folder `environment` names, and validates its
/// analyzer registration.
pub(crate) fn initialize_external_analyzer(
    extension_hosts: &BTreeMap<String, ExtensionHostConfiguration>,
    php_version: PHPVersion,
    enabled_plugins: &[String],
    disable_defaults: bool,
    environment: &Environment,
) -> Result<Option<ExternalAnalyzer>, ExternalAnalyzerError> {
    let trace_start = tracing::enabled!(tracing::Level::TRACE).then(Instant::now);
    let Some(hosts) = hosts(extension_hosts, environment)? else {
        tracing::trace!("No external analyzer hosts are enabled.");
        return Ok(None);
    };

    let analyzer = ExternalAnalyzer::initialize(hosts, php_version, enabled_plugins, disable_defaults)?;
    if let Some(start) = trace_start {
        tracing::trace!(
            extensions = analyzer.extensions().len(),
            plugins = analyzer.extensions().iter().map(|extension| extension.plugins.len()).sum::<usize>(),
            elapsed = ?start.elapsed(),
            "External analyzer hosts initialized."
        );
    }

    Ok(Some(analyzer))
}

/// Hands the extension hosts' initialization to the analysis, which runs it on its own thread when it first uses them, so
/// that thread's PHP context loads the hosts once and runs every hook. mago's SDK is in the cache folder `environment`
/// names.
pub(crate) fn start_external_analyzer(
    extension_hosts: &BTreeMap<String, ExtensionHostConfiguration>,
    php_version: PHPVersion,
    enabled_plugins: &[String],
    disable_defaults: bool,
    environment: &Environment,
) -> Option<Arc<ExternalAnalyzerHandle>> {
    if !extension_hosts.values().any(|host| host.enabled) {
        tracing::trace!("Skipping external analyzer initialization because no hosts are enabled.");
        return None;
    }

    let extension_hosts = extension_hosts.clone();
    let enabled_plugins = enabled_plugins.to_vec();
    let environment = environment.clone();
    tracing::trace!(
        enabled_hosts = extension_hosts.values().filter(|host| host.enabled).count(),
        "Deferring external analyzer initialization to its first use."
    );

    let initializer = Box::new(move || {
        apart_and_waited(|| {
            initialize_external_analyzer(&extension_hosts, php_version, &enabled_plugins, disable_defaults, &environment)
        })?
        .ok_or_else(|| ExternalAnalyzerError::protocol("external analyzer has no enabled hosts"))
    });

    Some(Arc::new(ExternalAnalyzerHandle::pending(initializer)))
}
