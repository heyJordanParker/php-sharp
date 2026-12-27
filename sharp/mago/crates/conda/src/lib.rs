//! Programs from a conda channel, as PostgreSQL from conda-forge: picks the newest version of each one a project names
//! with all it needs, and installs exactly what was picked into a folder.

use std::fmt;
use std::path::Path;
use std::str::FromStr;

use rattler::install::Installer;
use rattler::package_cache::PackageCache;
use rattler_conda_types::Channel;
use rattler_conda_types::ChannelConfig;
use rattler_conda_types::GenericVirtualPackage;
use rattler_conda_types::MatchSpec;
use rattler_conda_types::Matches;
use rattler_conda_types::PackageName;
use rattler_conda_types::ParseStrictness;
use rattler_conda_types::RepoDataRecord;
use rattler_conda_types::Subdir;
use rattler_conda_types::Version;
use rattler_repodata_gateway::Gateway;
use rattler_solve::SolverImpl;
use rattler_solve::SolverTask;
use rattler_solve::resolvo::Solver;
use serde::Deserialize;
use serde::Serialize;

/// One package of a conda channel as it was picked, which a lock keeps whole and `install` takes back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Program(RepoDataRecord);

impl Program {
    #[must_use]
    pub fn name(&self) -> &str {
        self.0.package_record.name.as_normalized()
    }

    #[must_use]
    pub fn version(&self) -> String {
        self.0.package_record.version.to_string()
    }

    /// Whether this package is one `spec` names, as `postgresql 18.*`.
    #[must_use]
    pub fn fits(&self, spec: &str) -> bool {
        MatchSpec::from_str(spec, ParseStrictness::Lenient).is_ok_and(|spec| spec.matches(&self.0.package_record))
    }
}

/// Picks the newest version of each program `specs` names from `channel`, with all it needs on `platform`.
///
/// A spec is as `postgresql` or `redis-server 8.*`, and a platform as `linux-64`. What a platform's computers are taken
/// to have is fixed, so the same specs pick the same packages on every computer. The packages come by name.
///
/// # Errors
///
/// A channel, platform or spec that doesn't parse, a channel that doesn't answer, and programs no versions of which fit.
pub fn pick(channel: &str, platform: &str, specs: &[&str], cache: &Path) -> Result<Vec<Program>, CondaError> {
    let channel = Channel::from_str(channel, &ChannelConfig::default_with_root_dir(cache.to_path_buf()))
        .map_err(CondaError::from_display)?;
    let platform = Subdir::from_str(platform).map_err(CondaError::from_display)?;
    let specs = specs
        .iter()
        .map(|spec| MatchSpec::from_str(spec, ParseStrictness::Lenient))
        .collect::<Result<Vec<_>, _>>()
        .map_err(CondaError::from_display)?;
    let gateway = Gateway::builder().with_client(client()?).with_cache_dir(cache.join("repodata")).finish();
    let available = runtime()?
        .block_on(async { gateway.query([channel], [platform, Subdir::NoArch], specs.clone()).recursive(true).await })
        .map_err(CondaError::from_display)?;
    let task = SolverTask { virtual_packages: assumed(platform)?, specs, ..SolverTask::from_iter(&available) };
    let mut picked = Solver.solve(task).map_err(CondaError::from_display)?.records;
    picked.sort_by(|a, b| a.package_record.name.cmp(&b.package_record.name));

    Ok(picked.into_iter().map(Program).collect())
}

/// Installs exactly `programs` into `prefix`, a folder that holds nothing else.
///
/// Each package is downloaded into `cache` once for every folder that takes it.
///
/// # Errors
///
/// A platform that doesn't parse, and a package that can't be downloaded, whose bytes aren't the ones picked, or that
/// can't be written.
pub fn install(programs: &[Program], platform: &str, prefix: &Path, cache: &Path) -> Result<(), CondaError> {
    let platform = Subdir::from_str(platform).map_err(CondaError::from_display)?;
    let records = programs.iter().map(|program| program.0.clone()).collect::<Vec<_>>();
    let installer = Installer::new()
        .with_download_client(client()?)
        .with_target_platform(platform)
        .with_package_cache(PackageCache::new(cache.join("packages")));
    runtime()?.block_on(installer.install(prefix, records)).map_err(CondaError::from_display)?;

    Ok(())
}

/// What every computer of `platform` is taken to have: Linux 4.18 with glibc 2.28, the oldest pixi takes, and macOS
/// 13.3, which every Mac on 13 can install and PostgreSQL 19 needs.
fn assumed(platform: Subdir) -> Result<Vec<GenericVirtualPackage>, CondaError> {
    let has: &[(&str, &str)] = if platform.is_linux() {
        &[("__unix", "0"), ("__linux", "4.18"), ("__glibc", "2.28")]
    } else if platform.is_osx() {
        &[("__unix", "0"), ("__osx", "13.3")]
    } else {
        &[]
    };

    has.iter()
        .map(|(name, version)| {
            Ok(GenericVirtualPackage {
                name: PackageName::try_from(*name).map_err(CondaError::from_display)?,
                version: Version::from_str(version).map_err(CondaError::from_display)?,
                build_string: "0".parse().map_err(CondaError::from_display)?,
            })
        })
        .collect()
}

/// The bytes at `url`, fetched as a channel's packages are.
///
/// # Errors
///
/// When it can't be reached, or answers with no success.
pub fn download(url: &str) -> Result<Vec<u8>, CondaError> {
    runtime()?.block_on(async {
        let answer = client()?.get(url).send().await.and_then(reqwest::Response::error_for_status);
        let bytes = answer.map_err(CondaError::from_display)?.bytes().await.map_err(CondaError::from_display)?;

        Ok(bytes.to_vec())
    })
}

/// What downloads from a channel. It trusts Mozilla's roots beside the system's, since a container often holds none of
/// its own, as a clean Debian does.
fn client() -> Result<reqwest::Client, CondaError> {
    let roots = webpki_root_certs::TLS_SERVER_ROOT_CERTS
        .iter()
        .map(|root| reqwest::Certificate::from_der(root))
        .collect::<Result<Vec<_>, _>>()
        .map_err(CondaError::from_display)?;

    reqwest::Client::builder().tls_certs_merge(roots).build().map_err(CondaError::from_display)
}

fn runtime() -> Result<tokio::runtime::Runtime, CondaError> {
    tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(CondaError::from_display)
}

/// Why programs couldn't be picked or installed, as rattler says it.
#[derive(Debug)]
pub struct CondaError(String);

impl CondaError {
    fn from_display(error: impl fmt::Display) -> Self {
        Self(error.to_string())
    }
}

impl fmt::Display for CondaError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for CondaError {}
