//! What a request costs php-http, in the instructions it retires, counted as `benchmark/runtime.sh` counted it: php-http
//! runs under callgrind on the first processor, and oha, on the second, answers 200 requests on one connection, then 3,000
//! more. The server's `SHARP_PERF_WINDOW=200:3000` switches callgrind's collection on around each of those 3,000
//! requests, so a worker's wait for the next one, start-up and compile are outside the count. The count is the median of
//! three runs.

use std::io::BufRead;
use std::io::Write;
use std::io::BufReader;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use clap::Args;

use super::Profile;
use super::median_of_three;
use super::read_profile;
use super::text_bytes;
use super::valgrind;
use crate::result::Counted;
use crate::result::Metric;
use crate::result::Suite;
use crate::result::grouped;
use crate::result::platform;

/// The requests oha answers before the window opens, which start the server's workers and warm what a request reads.
const WARMUP: u64 = 200;
/// The requests the window counts.
const REQUESTS: u64 = 3000;
/// How many times the last commits' count the next one may be before it is a rise, past its noise.
const GROWTH: f64 = 1.015;

#[derive(Debug, Args)]
pub struct Request {
    /// The engine's install folder, whose bin/php-http serves the project.
    #[arg(long)]
    install: PathBuf,
    /// The sharp that compiles the project, which requires this checkout's sharp/composer.
    #[arg(long)]
    sharp: PathBuf,
    /// The load generator's binary.
    #[arg(long)]
    oha: PathBuf,
    /// Serve benchmark/runtime/routes.php's front controller of this many routes, each request reaching the last.
    #[arg(long)]
    routes: Option<u32>,
}

/// Counts a request on the repository in the current folder, which is its root.
pub fn collect(request: &Request, commit: &str) -> Result<Counted> {
    let work = tempfile::tempdir()?;
    let url = prepare(request, work.path())?;
    let mut counts = [0.0; 3];
    let mut profiles = Vec::new();
    for (round, count) in counts.iter_mut().enumerate() {
        let profile = count_round(request, work.path(), round, &url)?;
        *count = (profile.total() / REQUESTS) as f64;
        writeln!(std::io::stderr(), "request round {}: {} instructions a request", round + 1, grouped(*count))?;
        profiles.push((*count, profile));
    }
    let mut medians = counts;
    let (value, spread) = median_of_three(&mut medians);
    if value == 0.0 {
        bail!("request counted 0 instructions over {} requests; the run measured nothing", grouped(REQUESTS as f64));
    }
    let profile = profiles.into_iter().find(|(count, _)| *count == value).map(|(_, profile)| profile);
    let server = request.install.join("bin/php-http");
    let mut metrics = std::collections::BTreeMap::new();
    metrics.insert("instructions_per_request".to_owned(), Metric { value, spread, bar: Some(GROWTH) });
    let binary = std::fs::metadata(&server).with_context(|| format!("sharp-perf can't read {}", server.display()))?;
    metrics.insert("binary_bytes".to_owned(), Metric { value: binary.len() as f64, spread: 0.0, bar: None });
    metrics.insert("text_bytes".to_owned(), Metric { value: text_bytes(&server)? as f64, spread: 0.0, bar: None });
    let functions = profile.map(|profile| profile.costliest()).unwrap_or_default();
    Ok(Counted { suite: Suite::Request, commit: commit.to_owned(), platform: platform(), metrics, functions })
}

/// The project the server serves, compiled in `work`, and the address a request goes to.
fn prepare(request: &Request, work: &Path) -> Result<String> {
    let benchmark = Path::new("benchmark/runtime").canonicalize().context("run sharp-perf in the repository's root")?;
    let library = Path::new("sharp/composer").canonicalize().context("run sharp-perf in the repository's root")?;
    std::fs::create_dir(work.join("app"))?;
    std::fs::copy(benchmark.join("composer.json"), work.join("composer.json"))?;
    std::fs::copy(benchmark.join("app/Module.sharp"), work.join("app/Module.sharp"))?;
    let mut url = "http://127.0.0.1:8080/".to_owned();
    match request.routes {
        Some(routes) => {
            run(Command::new("php").arg(benchmark.join("routes.php")).arg(work.join("app")).arg(routes.to_string()))?;
            url = format!("{url}r{}/7", routes - 1);
        }
        None => {
            std::fs::copy(benchmark.join("app/Web.sharp"), work.join("app/Web.sharp"))?;
        }
    }
    let repository = format!(r#"{{"type":"path","url":"{}","options":{{"symlink":false}}}}"#, library.display());
    run(Command::new("composer").args(["config", "--json", "repositories.library", &repository]).current_dir(work))?;
    run(Command::new("composer")
        .args(["require", "--quiet", "--no-interaction", "heyjordanparker/php-sharp-composer:@dev"])
        .current_dir(work))?;
    run(Command::new(&request.sharp).args(["--no-version-check", "build"]).current_dir(work))?;
    Ok(url)
}

/// One run of the count: php-http under valgrind answers the warmup and the window's requests, and stops.
fn count_round(request: &Request, work: &Path, round: usize, url: &str) -> Result<Profile> {
    let folder = work.join(format!("round-{round}"));
    std::fs::create_dir(&folder)?;
    let mut server = Command::new("taskset");
    server
        .args(["-c", "0"])
        .arg("valgrind")
        .args(valgrind(&folder, true).get_args())
        .arg(request.install.join("bin/php-http"))
        .arg(work.join("app/Web.sharp"))
        .args(["--listen", "127.0.0.1:8080"])
        .env("SHARP_PERF_WINDOW", format!("{WARMUP}:{REQUESTS}"))
        .stdout(Stdio::piped())
        .stderr(Stdio::from(std::fs::File::create(work.join(format!("server-{round}.log")))?));
    let mut server = server.spawn().context("sharp-perf can't start taskset and valgrind")?;
    let stdout = server.stdout.take().context("php-http's output is piped")?;
    let mut output = BufReader::new(stdout).lines();
    // The server says where it listens once every worker has started, so no request goes before that.
    let listening = output.by_ref().map_while(Result::ok).any(|line| line.starts_with("Now listening on"));
    if !listening {
        let log = std::fs::read_to_string(work.join(format!("server-{round}.log"))).unwrap_or_default();
        bail!("php-http under valgrind stopped before it listened:\n{log}");
    }
    let served = answer(request, work, round, WARMUP, url).and_then(|()| answer(request, work, round, REQUESTS, url));
    run(Command::new("kill").args(["-TERM", &server.id().to_string()]))?;
    server.wait()?;
    drop(output);
    served?;
    read_profile(&folder)
}

/// Sends `count` requests on one connection with oha on the second processor, and checks that every one answered 200.
fn answer(request: &Request, work: &Path, round: usize, count: u64, url: &str) -> Result<()> {
    let mut command = Command::new("taskset");
    command
        .args(["-c", "1"])
        .arg(&request.oha)
        .args(["--no-tui", "-c", "1", "--output-format", "json", "-n", &count.to_string()])
        .arg(url);
    let output = command.output().context("sharp-perf can't start oha")?;
    if !output.status.success() {
        bail!("oha failed: {}", String::from_utf8_lossy(&output.stderr));
    }
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).context("oha printed no JSON")?;
    let codes = report["statusCodeDistribution"].as_object().context("oha's report has no status codes")?;
    let served: u64 = codes.values().filter_map(serde_json::Value::as_u64).sum();
    let answered = codes.get("200").and_then(serde_json::Value::as_u64).unwrap_or(0);
    if answered != count || served != count {
        let log = std::fs::read_to_string(work.join(format!("server-{round}.log"))).unwrap_or_default();
        bail!("php-http answered {answered} of {count} requests with 200: {codes:?}\n{log}");
    }
    Ok(())
}

fn run(command: &mut Command) -> Result<()> {
    let output = command.output().with_context(|| format!("sharp-perf can't start {:?}", command.get_program()))?;
    if !output.status.success() {
        bail!(
            "{:?} failed:\n{}{}",
            command.get_program(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(())
}
