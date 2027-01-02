use std::collections::BTreeMap;
#[cfg(feature = "native")]
use std::hash::DefaultHasher;
#[cfg(feature = "native")]
use std::hash::Hash;
#[cfg(feature = "native")]
use std::hash::Hasher;
use std::path::Path;
use std::path::PathBuf;
#[cfg(feature = "native")]
use std::process::Command;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::Weak;
use std::time::Instant;

use mago_analyzer::external::ExternalAnalyzer;
use mago_analyzer::external::ExternalAnalyzerError;
use mago_analyzer::external::ExternalAnalyzerHandle;
#[cfg(feature = "native")]
use mago_extension::HostProgram;
use mago_extension::Hosts;
#[cfg(feature = "native")]
use mago_extension::ProcessHost;
use mago_extension::hosts::Reads;
use mago_extension_api::ExtensionHost;
use mago_extension_api::WorkerError;
use mago_linter::external::ExternalLintError;
use mago_linter::external::ExternalLinter;
use mago_php_version::PHPVersion;

#[cfg(feature = "native")]
use crate::commands::restore::Install;
use crate::config::Environment;
use crate::config::extension::ExtensionHostConfiguration;

/// The hosts this process runs for each configuration, while a linter or an analyzer holds them.
type Running = Vec<(BTreeMap<String, ExtensionHostConfiguration>, Weak<Hosts>)>;

static RUNNING: Mutex<Running> = Mutex::new(Vec::new());

/// The programs compiled for each configuration since the build that runs now started, or none between builds.
#[cfg(feature = "native")]
type Programs = Option<Vec<(BTreeMap<String, ExtensionHostConfiguration>, Vec<HostProgram>)>>;

#[cfg(feature = "native")]
static PROGRAMS: Mutex<Programs> = Mutex::new(None);

/// One build, whose analyzer and linter run the programs it compiled once for each configuration.
#[cfg(feature = "native")]
pub(crate) struct Build;

#[cfg(feature = "native")]
impl Build {
    pub(crate) fn start() -> Self {
        *PROGRAMS.lock().unwrap_or_else(PoisonError::into_inner) = Some(Vec::new());

        Self
    }
}

#[cfg(feature = "native")]
impl Drop for Build {
    fn drop(&mut self) {
        *PROGRAMS.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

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

    #[cfg(feature = "native")]
    return {
        let mut programs = PROGRAMS.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = programs.iter().flatten().find(|(configuration, _)| configuration == extension_hosts);
        let compiled = match kept {
            Some((_, compiled)) => compiled.clone(),
            None => compiled(&enabled, first.directory(), environment)?,
        };
        if let Some(programs) = programs.as_mut() {
            programs.push((extension_hosts.clone(), compiled.clone()));
        }

        Ok(Some(compiled.into_iter().map(|program| Box::new(ProcessHost::new(program)) as _).collect()))
    };

    #[cfg(not(feature = "native"))]
    {
        let cache = mago_sharp_lean::cache_root(environment).map_err(WorkerError::Sdk)?.join("sdk");
        let files = enabled.iter().map(|(name, host)| host.host_file(name)).collect();
        let library = crate::config::standard_library_folder().map(|library| library.join("autoload.php"));
        let autoload = mago_database::loader::vendor_folder(first.directory()).join("autoload.php");
        let hosts = Hosts::new(
            files,
            first.directory().to_path_buf(),
            &cache,
            library,
            autoload.is_file().then_some(autoload),
        )?;
        running.push((extension_hosts.clone(), Arc::downgrade(&hosts)));

        Ok(Some(boxed(&hosts)))
    }
}

/// Compiles each host of `enabled` to a program, for mago to run, in the project's folder of hosts under the cache
/// folder `environment` names. The caller holds [`RUNNING`], so one thread of the process compiles at a time.
#[cfg(feature = "native")]
fn compiled(
    enabled: &[(&String, &ExtensionHostConfiguration)],
    directory: &Path,
    environment: &Environment,
) -> Result<Vec<HostProgram>, WorkerError> {
    let mut project = DefaultHasher::new();
    directory.hash(&mut project);
    let cache = mago_sharp_lean::cache_root(environment).map_err(WorkerError::Sdk)?;
    let cache = cache.join("hosts").join(format!("{:016x}", project.finish()));
    enabled
        .iter()
        .map(|(name, configuration)| {
            let host = configuration.host_file(name);
            let unloaded = |message: String| WorkerError::Load { host: (*name).clone(), message, thrown: None };
            let (runtime, system) = Install::find().map_err(unloaded)?.native(false);
            let file = host.file.strip_prefix(directory).unwrap_or(&host.file).to_path_buf();
            // A program takes its place by a rename, so a run that started the one before it keeps that one.
            let building = cache.join(format!("{name}.{}", std::process::id()));
            std::fs::create_dir_all(&building).map_err(WorkerError::Sdk)?;
            let built = building.join(name.as_str());
            let mut compile = Command::new(std::env::current_exe().map_err(WorkerError::Sdk)?);
            compile.args(["debug", "native"]).arg(&built).arg("--runtime").arg(runtime);
            compile.arg("--system").arg(system).arg("--host").arg(&file).current_dir(directory);
            let output = mago_database::process::output(&mut compile).map_err(WorkerError::Sdk)?;
            let executable = cache.join(name.as_str());
            let placed = output.status.success().then(|| std::fs::rename(&built, &executable));
            std::fs::remove_dir_all(&building).map_err(WorkerError::Sdk)?;
            placed
                .ok_or_else(|| unloaded(String::from_utf8_lossy(&output.stderr).into_owned()))?
                .map_err(WorkerError::Sdk)?;
            tracing::debug!("Compiled the extension host `{name}`.");
            Ok(HostProgram {
                name: host.name,
                executable,
                file,
                directory: directory.to_path_buf(),
                environment: host.environment,
            })
        })
        .collect()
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
        initialize_external_analyzer(&extension_hosts, php_version, &enabled_plugins, disable_defaults, &environment)?
            .ok_or_else(|| ExternalAnalyzerError::protocol("external analyzer has no enabled hosts"))
    });

    Some(Arc::new(ExternalAnalyzerHandle::pending(initializer)))
}
