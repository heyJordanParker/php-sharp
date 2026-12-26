//! Picks one version of each package a project needs. Every release a requirement can reach is read first, then
//! resolvo chooses among them.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt;
use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::PoisonError;

use chrono::DateTime;
use chrono::TimeDelta;
use chrono::Utc;
use mago_database::project::on_platform;
use mago_hash::HashMap;
use resolvo::Candidates;
use resolvo::Condition;
use resolvo::ConditionId;
use resolvo::ConditionalRequirement;
use resolvo::Dependencies;
use resolvo::DependencyProvider;
use resolvo::HintDependenciesAvailable;
use resolvo::Interner;
use resolvo::KnownDependencies;
use resolvo::NameId;
use resolvo::Problem;
use resolvo::Requirement;
use resolvo::SolvableId;
use resolvo::Solver;
use resolvo::SolverCache;
use resolvo::StringId;
use resolvo::UnsolvableOrCancelled;
use resolvo::VersionSetId;
use resolvo::VersionSetUnionId;
use resolvo::conflict::ConflictCause;
use resolvo::conflict::ConflictEdge;
use resolvo::conflict::ConflictNode;
use resolvo::utils::Pool;
use resolvo::utils::VersionSet;

use crate::source::Registry;
use crate::source::Release;
use crate::source::SourceError;
use crate::version::Set;
use crate::version::Stability;
use crate::version::Version;
use crate::version::constraint;

/// How many packages are read at once, as Packagist asks of its clients.
pub(crate) const READS: usize = 10;

/// Which prereleases may be picked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Prerelease {
    Disallow,
    Allow,
    /// Of a package with no stable release.
    IfNecessary,
    /// Of a package the project asks a prerelease of.
    Explicit,
    #[default]
    IfNecessaryOrExplicit,
}

impl Prerelease {
    /// The mode as `sharp.toml` writes it.
    fn written(self) -> &'static str {
        match self {
            Self::Disallow => "disallow",
            Self::Allow => "allow",
            Self::IfNecessary => "if-necessary",
            Self::Explicit => "explicit",
            Self::IfNecessaryOrExplicit => "if-necessary-or-explicit",
        }
    }
}

/// Which of the versions that fit is picked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Strategy {
    #[default]
    Highest,
    Lowest,
    /// The lowest of what the project lists, the highest of what those need.
    LowestDirect,
}

/// What a package in several channels is taken from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Priority {
    /// The first channel that has the package, and no other.
    #[default]
    Strict,
    /// The first channel with a version that fits.
    Flexible,
    /// Whichever channel has the best version.
    Disabled,
}

/// A registry the project takes packages from.
pub struct Channel {
    /// As the project writes it, `packagist` or an address.
    pub name: String,
    pub registry: Registry,
    /// Holds back what was published too recently. `None` holds nothing back.
    pub cutoff: Option<Cutoff>,
}

/// The newest releases that may be picked, as `exclude-newer` writes it.
#[derive(Debug, Clone, Copy)]
pub enum Cutoff {
    /// Nothing published less than `age` before `now`.
    Age { age: TimeDelta, now: DateTime<Utc> },
    /// Nothing published after this date.
    Date(DateTime<Utc>),
}

impl Cutoff {
    fn holds(self, released: DateTime<Utc>) -> bool {
        match self {
            Self::Age { age, now } => released > now - age,
            Self::Date(date) => released > date,
        }
    }

    /// What holds back a release published at `released`.
    fn reason(self, released: DateTime<Utc>) -> String {
        match self {
            Self::Age { age, .. } => {
                let until = (released + age).date_naive();

                format!("and exclude-newer holds it back until {until}. It is set in sharp.toml.")
            }
            Self::Date(date) => {
                let date = date.date_naive();

                format!("and was released after {date}, the exclude-newer in sharp.toml.")
            }
        }
    }
}

/// A package the project lists.
#[derive(Debug, Clone)]
pub struct Listed {
    pub name: String,
    pub range: String,
    /// The one channel to take it from.
    pub channel: Option<String>,
    /// The feature that lists it. `None` for `[dependencies]`.
    pub feature: Option<String>,
    /// What its `[target.<platform>]` table names. `None` for a table every platform takes.
    pub platform: Option<String>,
}

/// What a project asks the solver for.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// The project's own name, as errors write it.
    pub project: String,
    pub requires: Vec<Listed>,
    /// Ranges a package must be in when something else brings it.
    pub constraints: Vec<(String, String)>,
    /// Ranges that replace whatever any package asks of the one named.
    pub overrides: Vec<(String, String)>,
    /// Packages taken from git, a folder or an archive, each the one release its source holds.
    pub fixed: Vec<(String, Release)>,
    /// The engine's version and extensions.
    pub platform: Vec<(String, Version)>,
    /// Versions to keep when they still fit.
    pub locked: Vec<(String, Version)>,
    /// Versions the project installed before `sharp init` moved it, which no date, advisory or prerelease mode leaves
    /// out.
    pub held: Vec<(String, Version)>,
    pub ignored_advisories: Vec<String>,
    pub prerelease: Prerelease,
    pub strategy: Strategy,
    pub priority: Priority,
    /// The platform being solved for, as `linux-64`, which picks what each package's own tables add.
    pub target: Option<String>,
}

impl Request {
    /// The request as `platform` makes it.
    #[must_use]
    pub fn on(&self, platform: &str) -> Self {
        let requires = on_platform(
            &self.requires,
            platform,
            |listed| listed.platform.as_deref(),
            |listed| (listed.name.clone(), listed.feature.clone()),
        );

        Self { requires: requires.into_iter().cloned().collect(), target: Some(platform.to_owned()), ..self.clone() }
    }
}

/// One package of the answer.
#[derive(Debug, Clone)]
pub struct Chosen {
    pub name: String,
    pub release: Release,
    /// The channel it comes from. `None` for a package from git, a folder or an archive.
    pub channel: Option<String>,
    /// The features that ask for it, when `[dependencies]` doesn't.
    pub features: Vec<String>,
}

/// Why no answer was found.
#[derive(Debug)]
pub enum SolveError {
    /// No version of `name` satisfies everything that asks for it.
    NoFit {
        name: String,
        askers: Vec<(String, String)>,
        /// For each reason, the newest version that fits every asker and was left out, and the reason.
        left_out: Vec<(String, String)>,
    },
    /// None of the channels asked has the package.
    NoPackage {
        name: String,
        channels: Vec<String>,
    },
    /// A channel holds releases back by date and gives no dates.
    NoDates {
        channel: String,
    },
    /// A range the project writes is no range.
    Range {
        name: String,
        range: String,
    },
    Source(SourceError),
}

impl fmt::Display for SolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFit { name, askers, left_out } => {
                write!(f, "no version of {name} fits:")?;
                for (asker, asks) in askers {
                    write!(f, "\n  {asker} {asks}")?;
                }
                for (version, reason) in left_out {
                    write!(f, "\n  {version} fits, {reason}")?;
                }
                if left_out.is_empty() {
                    write!(f, "\n  Change one, or force a version in [dependency-overrides].")?;
                }

                Ok(())
            }
            Self::NoPackage { name, channels } => {
                let has = if channels.len() == 1 { "has" } else { "have" };
                write!(f, "{} {has} no package \"{name}\".", channels.join(" and "))
            }
            Self::NoDates { channel } => write!(
                f,
                "{channel} gives no release dates, so exclude-newer can't hold there.\n  Write it as {{ channel = \
                 \"{channel}\", exclude-newer = false }}."
            ),
            Self::Range { name, range } => write!(f, "{name} = \"{range}\" is not a version range."),
            Self::Source(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for SolveError {}

impl From<SourceError> for SolveError {
    fn from(error: SourceError) -> Self {
        Self::Source(error)
    }
}

/// The versions of one package that answer the request.
///
/// # Errors
///
/// When nothing fits, a source can't be read, or a range is no range.
pub fn solve(request: &Request, channels: &[Channel]) -> Result<Vec<Chosen>, SolveError> {
    let ranges = Ranges::read(request)?;
    let loaded = load(request, &ranges, channels)?;
    missing(request, channels, &loaded)?;
    let provider = Provider::new(request, &ranges, channels, loaded)?;

    let mut requirements = Vec::new();
    for listed in &request.requires {
        if is_platform(&listed.name) {
            if !platform_has(&request.platform, &listed.name, &listed.range) {
                return Err(SolveError::NoFit {
                    name: listed.name.clone(),
                    askers: vec![(request.project.clone(), format!("asks for {}", listed.range))],
                    left_out: Vec::new(),
                });
            }
            continue;
        }

        requirements.push(ConditionalRequirement::from(provider.requirement(&listed.name, &listed.range)));
    }
    let constraints = request
        .constraints
        .iter()
        .filter_map(|(name, range)| Some(provider.versions(name, constraint(range)?, range)))
        .collect();

    let mut solver = Solver::new(provider);
    let problem = Problem::new().requirements(requirements).constraints(constraints);
    let ids = match solver.solve(problem) {
        Ok(ids) => ids,
        Err(UnsolvableOrCancelled::Unsolvable(conflict)) => {
            let graph = conflict.graph(&solver);
            let mut edges = Vec::new();
            for edge in graph.graph.edge_indices() {
                let Some((source, _)) = graph.graph.edge_endpoints(edge) else { continue };
                let source = match graph.graph[source] {
                    ConflictNode::Root => None,
                    ConflictNode::Solvable(solvable) => Some(solvable),
                    _ => continue,
                };
                edges.push((source, graph.graph[edge]));
            }

            return Err(solver.provider().explain(&edges));
        }
        // The provider asks for no cancellation.
        Err(UnsolvableOrCancelled::Cancelled(_)) => unreachable!("the solve is never cancelled"),
    };

    let provider = solver.provider();
    let mut chosen: Vec<Chosen> = ids.into_iter().map(|solvable| provider.chosen(solvable)).collect();
    chosen.sort_by(|a, b| a.name.cmp(&b.name));
    name_features(request, &mut chosen);

    Ok(chosen)
}

/// Writes on each package the features that ask for it, when nothing `[dependencies]` lists needs it. The project has
/// one vendor/, so one solve answers `[dependencies]` and every feature together, and this tells them apart after.
fn name_features(request: &Request, chosen: &mut [Chosen]) {
    let reached = |feature: Option<&str>| {
        let listed = request.requires.iter().filter(|listed| listed.feature.as_deref() == feature);
        let mut pending: Vec<&str> = listed.map(|listed| listed.name.as_str()).collect();
        let mut reached = BTreeSet::new();
        while let Some(name) = pending.pop() {
            for (index, package) in chosen.iter().enumerate() {
                let stands = |kind| package.release.links(kind).any(|(linked, _)| linked == name);
                if (package.name == name || stands("replace") || stands("provide")) && reached.insert(index) {
                    pending.extend(
                        package.release.requires(request.target.as_deref()).into_iter().map(|(needed, _)| needed),
                    );
                }
            }
        }

        reached
    };
    let needed = reached(None);
    let mut features = vec![Vec::new(); chosen.len()];
    let names: BTreeSet<&str> = request.requires.iter().filter_map(|listed| listed.feature.as_deref()).collect();
    for name in names {
        for index in reached(Some(name)).difference(&needed) {
            features[*index].push(name.to_owned());
        }
    }

    for (package, features) in chosen.iter_mut().zip(features) {
        package.features = features;
    }
}

/// The project's own ranges, read.
struct Ranges {
    overrides: HashMap<String, (Set, String)>,
    /// The least stable prerelease the project asks of each package it names one of.
    asked: HashMap<String, Stability>,
    direct: BTreeSet<String>,
}

impl Ranges {
    fn read(request: &Request) -> Result<Self, SolveError> {
        let read = |name: &str, range: &str| {
            constraint(range).ok_or_else(|| SolveError::Range { name: name.to_owned(), range: range.to_owned() })
        };

        let mut overrides = HashMap::default();
        for (name, range) in &request.overrides {
            overrides.insert(name.clone(), (read(name, range)?, range.clone()));
        }
        for (name, range) in &request.constraints {
            read(name, range)?;
        }

        let mut asked = HashMap::default();
        let mut direct = BTreeSet::new();
        for listed in &request.requires {
            read(&listed.name, &listed.range)?;
            direct.insert(listed.name.clone());
        }
        let written = request.requires.iter().map(|listed| (&listed.name, &listed.range));
        for (name, range) in written.chain(request.overrides.iter().map(|(name, range)| (name, range))) {
            if let Some(stability) = asked_stability(range) {
                asked.insert(name.clone(), stability);
            }
        }

        Ok(Self { overrides, asked, direct })
    }
}

/// The least stable prerelease `range` names, by `@beta` or by a version such as `2.0.0-beta1` or `dev-main`.
fn asked_stability(range: &str) -> Option<Stability> {
    let range = range.to_ascii_lowercase();
    if range.contains("dev") {
        return Some(Stability::Dev);
    }

    [("alpha", Stability::Alpha), ("beta", Stability::Beta), ("rc", Stability::Rc)]
        .into_iter()
        .find(|(word, _)| range.contains(&format!("@{word}")) || range.contains(&format!("-{word}")))
        .map(|(_, stability)| stability)
}

fn is_platform(name: &str) -> bool {
    !name.contains('/')
}

fn platform_has(platform: &[(String, Version)], name: &str, range: &str) -> bool {
    constraint(range).is_some_and(|set| platform.iter().any(|(has, version)| has == name && set.contains(version)))
}

/// A release read for the solve, and why it can't be picked if it can't.
struct Candidate {
    name: String,
    release: Release,
    channel: Option<usize>,
    /// The version a branch stands for, as `2.x-dev`.
    alias: Option<Version>,
    left_out: Option<(Left, String)>,
}

/// Why a release can't be picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Left {
    Prerelease,
    Newer,
    Vulnerable,
    Engine,
}

impl Candidate {
    fn is_in(&self, set: &Set) -> bool {
        set.contains(&self.release.version) || self.alias.as_ref().is_some_and(|alias| set.contains(alias))
    }

    /// The range this release gives of `other`, by `replace` or `provide`. `self.version` is its own version.
    fn link(&self, range: &str) -> Option<Set> {
        if range == "self.version" { Some(Set::singleton(self.release.version.clone())) } else { constraint(range) }
    }
}

/// Each package read, with the channel of each release.
type Loaded = BTreeMap<String, Vec<(Option<usize>, Release)>>;

/// Refuses a package the project lists that no channel asked has, and that no release read stands in for.
fn missing(request: &Request, channels: &[Channel], loaded: &Loaded) -> Result<(), SolveError> {
    let stands_in = |name: &str| {
        loaded.values().flatten().any(|(_, release)| {
            ["replace", "provide"].iter().any(|kind| release.links(kind).any(|(linked, _)| linked == name))
        })
    };
    for listed in request.requires.iter().filter(|listed| !is_platform(&listed.name)) {
        if loaded.get(&listed.name).is_some_and(|releases| !releases.is_empty()) || stands_in(&listed.name) {
            continue;
        }

        let asked: Vec<&Channel> =
            channels.iter().filter(|channel| listed.channel.as_ref().is_none_or(|pin| *pin == channel.name)).collect();
        // Its branches are read only when a range asks for one, so a package of branches alone is looked for again.
        let mut found = asked.is_empty();
        for channel in &asked {
            found |= !channel.registry.releases(&listed.name, true)?.is_empty();
        }
        if !found {
            let channels = asked
                .iter()
                .map(|channel| if channel.name == "packagist" { "packagist.org" } else { &channel.name }.to_owned())
                .collect();

            return Err(SolveError::NoPackage { name: listed.name.clone(), channels });
        }
    }

    Ok(())
}

#[derive(Default)]
struct Queue {
    pending: Vec<(String, Set, Option<String>, bool)>,
    wanted: HashMap<String, (Set, bool)>,
    loaded: Loaded,
    busy: usize,
    failed: Option<SourceError>,
}

/// Reads every package a requirement can reach: the releases in range of each, and what those need.
fn load(request: &Request, ranges: &Ranges, channels: &[Channel]) -> Result<Loaded, SolveError> {
    let mut queue = Queue::default();
    for listed in request.requires.iter().filter(|listed| !is_platform(&listed.name)) {
        let Some(set) = constraint(&listed.range) else { continue };
        let branches = listed.range.contains("dev") || request.prerelease == Prerelease::Allow;
        queue.pending.push((listed.name.clone(), set, listed.channel.clone(), branches));
    }

    let queue = Mutex::new(queue);
    let changed = Condvar::new();
    let lock = || queue.lock().unwrap_or_else(PoisonError::into_inner);
    std::thread::scope(|scope| {
        for _ in 0..READS {
            scope.spawn(|| {
                loop {
                    let mut state = lock();
                    if state.failed.is_some() {
                        changed.notify_all();
                        return;
                    }
                    let Some((name, range, pin, branches)) = state.pending.pop() else {
                        if state.busy == 0 {
                            changed.notify_all();
                            return;
                        }
                        drop(changed.wait(state).unwrap_or_else(PoisonError::into_inner));
                        continue;
                    };
                    // A name another thread is reading waits until its releases are in.
                    if state.wanted.contains_key(&name) && !state.loaded.contains_key(&name) {
                        state.pending.insert(0, (name, range, pin, branches));
                        drop(changed.wait(state).unwrap_or_else(PoisonError::into_inner));
                        continue;
                    }

                    let range = ranges.overrides.get(&name).map_or(range, |(set, _)| set.clone());
                    let (old, had_branches) = state.wanted.get(&name).cloned().unwrap_or_else(|| (Set::empty(), false));
                    let new = old.union(&range);
                    let read_again = !state.loaded.contains_key(&name) || (branches && !had_branches);
                    if new == old && !read_again {
                        continue;
                    }
                    state.wanted.insert(name.clone(), (new.clone(), branches || had_branches));
                    state.busy += 1;
                    let known = if read_again { None } else { state.loaded.get(&name).cloned() };
                    drop(state);

                    let releases = match known {
                        Some(releases) => Ok(releases),
                        None => read(request, channels, &name, pin.as_deref(), branches || had_branches),
                    };

                    let mut state = lock();
                    state.busy -= 1;
                    match releases {
                        Ok(releases) => {
                            for (_, release) in releases.iter().filter(|(_, release)| new.contains(&release.version)) {
                                for (needed, written) in release.requires(request.target.as_deref()) {
                                    if is_platform(needed) {
                                        continue;
                                    }
                                    let Some(set) = constraint(written) else { continue };
                                    state.pending.push((needed.to_owned(), set, None, written.contains("dev")));
                                }
                            }
                            state.loaded.insert(name, releases);
                        }
                        Err(error) => state.failed = Some(error),
                    }
                    changed.notify_all();
                }
            });
        }
    });

    let queue = queue.into_inner().unwrap_or_else(PoisonError::into_inner);
    match queue.failed {
        Some(error) => Err(error.into()),
        None => Ok(queue.loaded),
    }
}

/// The releases of `name` from its source, or from the channels in order.
fn read(
    request: &Request,
    channels: &[Channel],
    name: &str,
    pin: Option<&str>,
    branches: bool,
) -> Result<Vec<(Option<usize>, Release)>, SourceError> {
    if let Some((_, release)) = request.fixed.iter().find(|(fixed, _)| fixed == name) {
        return Ok(vec![(None, release.clone())]);
    }

    let pin = pin.or_else(|| {
        request.requires.iter().find(|listed| listed.name == name).and_then(|listed| listed.channel.as_deref())
    });
    let mut releases: Vec<(Option<usize>, Release)> = Vec::new();
    for (index, channel) in channels.iter().enumerate() {
        if pin.is_some_and(|pin| pin != channel.name) {
            continue;
        }

        let found = channel.registry.releases(name, branches)?;
        let some = !found.is_empty();
        for release in found {
            if !releases.iter().any(|(_, had)| had.version == release.version) {
                releases.push((Some(index), release));
            }
        }
        if some && request.priority == Priority::Strict {
            break;
        }
    }

    Ok(releases)
}

/// The versions a requirement takes, as resolvo holds them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Wanted {
    Versions {
        set: Set,
        written: String,
    },
    /// These releases and no others: the ones that stand in for another package.
    Among(Vec<SolvableId>),
}

/// The candidate a solvable is.
struct Record(usize);

impl fmt::Display for Record {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl VersionSet for Wanted {
    type V = Record;
}

/// What asks for one package, by the asker and, for the project, by what it asks, since each of its tables may ask:
/// the highest of the asker's versions that asks, and what it asks.
type Askers = BTreeMap<(String, Option<String>), (Option<Version>, String, Set)>;

/// Who stands in for a package.
struct Stand {
    solvable: SolvableId,
    range: Set,
    replaces: bool,
}

struct Provider<'request> {
    request: &'request Request,
    ranges: &'request Ranges,
    channels: &'request [Channel],
    pool: Pool<Wanted, String>,
    candidates: Vec<Candidate>,
    solvables: Vec<SolvableId>,
    named: HashMap<String, Vec<SolvableId>>,
    /// The releases that replace or provide each name.
    stands: HashMap<String, Vec<Stand>>,
    reasons: RefCell<HashMap<String, StringId>>,
}

impl<'request> Provider<'request> {
    fn new(
        request: &'request Request,
        ranges: &'request Ranges,
        channels: &'request [Channel],
        loaded: Loaded,
    ) -> Result<Self, SolveError> {
        let mut advised = BTreeMap::new();
        for (index, channel) in channels.iter().enumerate() {
            let names: Vec<&str> = loaded
                .iter()
                .filter(|(_, releases)| releases.iter().any(|(from, _)| *from == Some(index)))
                .map(|(name, _)| name.as_str())
                .collect();
            for (name, advisories) in channel.registry.advisories(&names)? {
                advised.insert((index, name), advisories);
            }
        }

        let mut provider = Self {
            request,
            ranges,
            channels,
            pool: Pool::new(),
            candidates: Vec::new(),
            solvables: Vec::new(),
            named: HashMap::default(),
            stands: HashMap::default(),
            reasons: RefCell::default(),
        };

        for (name, releases) in loaded {
            let has_stable = releases.iter().any(|(_, release)| release.version.stability() >= Stability::Stable);
            let name_id = provider.pool.intern_package_name(name.clone());
            let mut solvables = Vec::new();
            for (channel, release) in releases {
                let alias = release
                    .fields
                    .get("extra")
                    .and_then(|extra| extra.get("branch-alias"))
                    .and_then(|aliases| aliases.get(&release.written))
                    .and_then(|alias| alias.as_str())
                    .and_then(Version::parse);
                let mut left_out = None;
                let stability = release.version.stability();
                if stability < Stability::Stable && !provider.takes_prerelease(&name, stability, has_stable) {
                    let mode = request.prerelease.written();
                    let reason = format!("and is a prerelease. prerelease-mode in sharp.toml is \"{mode}\".");
                    left_out = Some((Left::Prerelease, reason));
                }
                if let Some(from) = channel {
                    if let Some(cutoff) = channels[from].cutoff {
                        match release.released {
                            None => return Err(SolveError::NoDates { channel: channels[from].name.clone() }),
                            Some(released) if cutoff.holds(released) => {
                                let reason = cutoff.reason(released);
                                left_out = Some((Left::Newer, reason));
                            }
                            Some(_) => {}
                        }
                    }
                    let advisory = advised.get(&(from, name.clone())).into_iter().flatten().find(|advisory| {
                        let ignored = |id: &str| request.ignored_advisories.iter().any(|ignore| ignore == id);

                        advisory.affected.contains(&release.version)
                            && !ignored(&advisory.id)
                            && !advisory.cve.as_deref().is_some_and(ignored)
                    });
                    if let Some(advisory) = advisory {
                        let id = advisory.cve.as_deref().unwrap_or(&advisory.id);
                        let allows = format!("[advisories] ignore = [\"{id}\"] allows it.");
                        left_out = Some((Left::Vulnerable, format!("and has the known vulnerability {id}. {allows}")));
                    }
                }
                if request.held.iter().any(|(held, version)| *held == name && *version == release.version) {
                    left_out = None;
                }
                for (needed, written) in release.requires(request.target.as_deref()) {
                    if is_platform(needed) && !platform_has(&request.platform, needed, written) {
                        let mut reason = format!("and needs {needed} {written}.");
                        let engine = request.platform.iter().find(|(name, _)| name == needed && name == "php");
                        if let Some((_, Version::Release { numbers: [major, minor, ..], .. })) = engine {
                            reason = format!("{reason} This sharp runs packages for php {major}.{minor}.");
                        }
                        left_out = Some((Left::Engine, reason));
                    }
                }

                let solvable = provider.pool.intern_solvable(name_id, Record(provider.candidates.len()));
                solvables.push(solvable);
                provider.solvables.push(solvable);
                provider.candidates.push(Candidate { name: name.clone(), release, channel, alias, left_out });
            }
            provider.named.insert(name, solvables);
        }

        for (candidate, solvable) in provider.candidates.iter().zip(&provider.solvables) {
            if candidate.left_out.is_some() {
                continue;
            }
            for (kind, replaces) in [("replace", true), ("provide", false)] {
                for (name, range) in candidate.release.links(kind) {
                    let Some(range) = candidate.link(range) else { continue };
                    if name != candidate.name {
                        let stand = Stand { solvable: *solvable, range, replaces };
                        provider.stands.entry(name.to_owned()).or_default().push(stand);
                    }
                }
            }
        }

        Ok(provider)
    }

    fn takes_prerelease(&self, name: &str, stability: Stability, has_stable: bool) -> bool {
        let asked = self.ranges.asked.get(name).is_some_and(|least| stability >= *least);

        match self.request.prerelease {
            Prerelease::Disallow => false,
            Prerelease::Allow => true,
            Prerelease::IfNecessary => !has_stable,
            Prerelease::Explicit => asked,
            Prerelease::IfNecessaryOrExplicit => !has_stable || asked,
        }
    }

    fn candidate(&self, solvable: SolvableId) -> &Candidate {
        &self.candidates[self.pool.resolve_solvable(solvable).record.0]
    }

    fn versions(&self, name: &str, set: Set, written: &str) -> VersionSetId {
        let name = self.pool.intern_package_name(name.to_owned());

        self.pool.intern_version_set(name, Wanted::Versions { set, written: written.to_owned() })
    }

    /// The releases of one package among `solvables`.
    fn among(&self, name: &str, solvables: Vec<SolvableId>) -> VersionSetId {
        let name = self.pool.intern_package_name(name.to_owned());

        self.pool.intern_version_set(name, Wanted::Among(solvables))
    }

    /// What asking for `name` in `range` takes: that package in range, or a release that stands in for it.
    fn requirement(&self, name: &str, range: &str) -> Requirement {
        let (set, written) = self
            .ranges
            .overrides
            .get(name)
            .cloned()
            .unwrap_or_else(|| (constraint(range).unwrap_or_else(Set::empty), range.to_owned()));
        let mut others: BTreeMap<&str, Vec<SolvableId>> = BTreeMap::new();
        for stand in self.stands.get(name).into_iter().flatten() {
            if !stand.range.intersection(&set).is_empty() {
                others.entry(&self.candidate(stand.solvable).name).or_default().push(stand.solvable);
            }
        }

        let own = self.versions(name, set, &written);
        if others.is_empty() {
            return Requirement::Single(own);
        }

        let others: Vec<VersionSetId> = others.into_iter().map(|(name, among)| self.among(name, among)).collect();

        Requirement::Union(self.pool.intern_version_set_union(own, others.into_iter()))
    }

    /// What may not be installed beside `solvable`: what it replaces, what else replaces that, and what it conflicts
    /// with.
    fn excluded_by(&self, solvable: SolvableId) -> Vec<VersionSetId> {
        let candidate = self.candidate(solvable);
        let mut constrains = Vec::new();

        for (name, _) in candidate.release.links("replace") {
            if name == candidate.name {
                continue;
            }
            if self.named.contains_key(name) {
                constrains.push(self.among(name, Vec::new()));
            }
            constrains.extend(self.without_replacers(name, &Set::full(), &candidate.name));
        }

        for (name, range) in candidate.release.links("conflict") {
            let Some(set) = candidate.link(range) else { continue };
            if name == candidate.name {
                continue;
            }
            if self.named.contains_key(name) {
                constrains.push(self.versions(name, set.complement(), &format!("conflicts {range}")));
            }
            constrains.extend(self.without_replacers(name, &set, &candidate.name));
        }

        constrains
    }

    /// Each other package that replaces `name` in `range`, held to its releases that don't.
    fn without_replacers(&self, name: &str, range: &Set, except: &str) -> Vec<VersionSetId> {
        let mut replacing: BTreeMap<&str, Vec<SolvableId>> = BTreeMap::new();
        for stand in self.stands.get(name).into_iter().flatten() {
            let by = &self.candidate(stand.solvable).name;
            if stand.replaces && by != except && !stand.range.intersection(range).is_empty() {
                replacing.entry(by).or_default().push(stand.solvable);
            }
        }

        replacing
            .into_iter()
            .map(|(by, replacing)| {
                let rest = self.named[by].iter().copied().filter(|solvable| !replacing.contains(solvable)).collect();

                self.among(by, rest)
            })
            .collect()
    }

    fn chosen(&self, solvable: SolvableId) -> Chosen {
        let candidate = self.candidate(solvable);

        Chosen {
            name: candidate.name.clone(),
            release: candidate.release.clone(),
            channel: candidate.channel.map(|channel| self.channels[channel].name.clone()),
            features: Vec::new(),
        }
    }

    /// Names the package no version of which satisfies everything that asks for it, and who asks.
    fn explain(&self, edges: &[(Option<SolvableId>, ConflictEdge)]) -> SolveError {
        let mut asks: BTreeMap<String, Askers> = BTreeMap::new();
        for (source, edge) in edges {
            let version_set = match edge {
                ConflictEdge::Requires(requirement) => match requirement.requirement {
                    Requirement::Single(version_set) => version_set,
                    Requirement::Union(union) => match self.pool.resolve_version_set_union(union).next() {
                        Some(version_set) => version_set,
                        None => continue,
                    },
                },
                ConflictEdge::Conflict(ConflictCause::Constrains(version_set)) => *version_set,
                ConflictEdge::Conflict(_) => continue,
            };
            let Wanted::Versions { set, written } = self.pool.resolve_version_set(version_set) else { continue };
            let name = self.pool.resolve_package_name(self.pool.resolve_version_set_package_name(version_set));
            let entries = asks.entry(name.clone()).or_default();
            let text = match written.strip_prefix("conflicts ") {
                Some(range) => format!("conflicts with {range}"),
                None => format!("asks for {written}"),
            };
            match source {
                None if matches!(edge, ConflictEdge::Requires(_)) => self.ask_by_table(name, entries),
                None => {
                    let project = self.request.project.clone();
                    entries.insert((project, Some(text.clone())), (None, text, set.clone()));
                }
                Some(solvable) => {
                    let candidate = self.candidate(*solvable);
                    let version = Some(candidate.release.version.clone());
                    let entry = entries.entry((candidate.name.clone(), None));
                    let entry = entry.or_insert_with(|| (version.clone(), text.clone(), set.clone()));
                    if entry.0 < version {
                        *entry = (version, text, set.clone());
                    }
                }
            }
        }

        let fits = |name: &str, askers: &Askers| -> Vec<&Candidate> {
            let named = self.named.get(name).into_iter().flatten();

            named
                .map(|solvable| self.candidate(*solvable))
                .filter(|candidate| askers.values().all(|(_, _, set)| candidate.is_in(set)))
                .collect()
        };
        let Some((name, askers)) = asks.iter().max_by_key(|(name, askers)| {
            let satisfiable = fits(name, askers).iter().any(|candidate| candidate.left_out.is_none());

            (!satisfiable, askers.len(), std::cmp::Reverse((*name).clone()))
        }) else {
            let name = self.request.project.clone();

            return SolveError::NoFit { name, askers: Vec::new(), left_out: Vec::new() };
        };

        let mut left_out = fits(name, askers);
        left_out.sort_by(|a, b| b.release.version.cmp(&a.release.version));
        let mut reasons = Vec::new();
        let left_out = left_out
            .into_iter()
            .filter_map(|candidate| {
                let (reason, text) = candidate.left_out.as_ref()?;
                if reasons.contains(reason) {
                    return None;
                }
                reasons.push(*reason);

                Some((candidate.release.written.clone(), text.clone()))
            })
            .collect();

        let project = &self.request.project;
        let mut askers: Vec<(String, String, bool)> = askers
            .iter()
            .map(|((asker, _), (version, text, _))| {
                let by_project = version.is_none() && asker.starts_with(project.as_str());
                let asker = version.as_ref().map_or_else(|| asker.clone(), |version| format!("{asker} {version}"));

                (asker, text.clone(), by_project)
            })
            .collect();
        askers.sort_by_key(|(_, _, by_project)| !by_project);
        let askers = askers.into_iter().map(|(asker, text, _)| (asker, text)).collect();

        SolveError::NoFit { name: name.clone(), askers, left_out }
    }

    /// One line for each table of the project that lists `name`: `[dependencies]`, and each feature.
    fn ask_by_table(&self, name: &str, askers: &mut Askers) {
        for listed in self.request.requires.iter().filter(|listed| listed.name == name) {
            let (set, range) = self
                .ranges
                .overrides
                .get(name)
                .cloned()
                .unwrap_or_else(|| (constraint(&listed.range).unwrap_or_else(Set::empty), listed.range.clone()));
            let project = &self.request.project;
            let asker = listed
                .feature
                .as_ref()
                .map_or_else(|| project.clone(), |feature| format!("{project}'s {feature} feature"));
            let text = format!("asks for {range}");
            askers.insert((asker, Some(text.clone())), (None, text, set));
        }
    }
}

impl Interner for Provider<'_> {
    type NameId = NameId;
    type SolvableId = SolvableId;

    fn display_solvable(&self, solvable: SolvableId) -> impl fmt::Display + '_ {
        let candidate = self.candidate(solvable);

        format!("{} {}", candidate.name, candidate.release.version)
    }

    fn display_name(&self, name: NameId) -> impl fmt::Display + '_ {
        self.pool.resolve_package_name(name).clone()
    }

    fn display_version_set(&self, version_set: VersionSetId) -> impl fmt::Display + '_ {
        match self.pool.resolve_version_set(version_set) {
            Wanted::Versions { written, .. } => written.clone(),
            Wanted::Among(_) => String::new(),
        }
    }

    fn display_string(&self, string_id: StringId) -> impl fmt::Display + '_ {
        self.pool.resolve_string(string_id).to_owned()
    }

    fn version_set_name(&self, version_set: VersionSetId) -> NameId {
        self.pool.resolve_version_set_package_name(version_set)
    }

    fn solvable_name(&self, solvable: SolvableId) -> NameId {
        self.pool.resolve_solvable(solvable).name
    }

    fn version_sets_in_union(&self, union: VersionSetUnionId) -> impl Iterator<Item = VersionSetId> {
        self.pool.resolve_version_set_union(union)
    }

    fn resolve_condition(&self, condition: ConditionId) -> Condition {
        self.pool.resolve_condition(condition).clone()
    }
}

#[expect(clippy::future_not_send, reason = "resolvo runs the provider on one thread")]
impl DependencyProvider for Provider<'_> {
    async fn filter_candidates(
        &self,
        candidates: &[SolvableId],
        version_set: VersionSetId,
        inverse: bool,
    ) -> Vec<SolvableId> {
        let wanted = self.pool.resolve_version_set(version_set);

        candidates
            .iter()
            .copied()
            .filter(|&solvable| {
                let takes = match wanted {
                    Wanted::Versions { set, .. } => self.candidate(solvable).is_in(set),
                    Wanted::Among(among) => among.contains(&solvable),
                };

                takes != inverse
            })
            .collect()
    }

    async fn get_candidates(&self, name: NameId) -> Option<Candidates> {
        let name = self.pool.resolve_package_name(name);
        let mut candidates =
            Candidates { hint_dependencies_available: HintDependenciesAvailable::All, ..Default::default() };
        for &solvable in self.named.get(name).into_iter().flatten() {
            let candidate = self.candidate(solvable);
            candidates.candidates.push(solvable);
            if let Some((_, reason)) = &candidate.left_out {
                let mut reasons = self.reasons.borrow_mut();
                let reason = *reasons.entry(reason.clone()).or_insert_with(|| self.pool.intern_string(reason.as_str()));
                candidates.excluded.push((solvable, reason));
            } else if self
                .request
                .locked
                .iter()
                .any(|(locked, version)| locked == name && *version == candidate.release.version)
            {
                candidates.favored = Some(solvable);
            }
        }

        Some(candidates)
    }

    async fn sort_candidates(&self, _: &SolverCache<Self>, solvables: &mut [SolvableId]) {
        solvables.sort_by_cached_key(|&solvable| {
            let candidate = self.candidate(solvable);
            let version = candidate.alias.as_ref().unwrap_or(&candidate.release.version).clone();
            let lowest = match self.request.strategy {
                Strategy::Highest => false,
                Strategy::Lowest => true,
                Strategy::LowestDirect => self.ranges.direct.contains(&candidate.name),
            };
            // The channel counts first when the priority is flexible, and not at all otherwise.
            let channel = match self.request.priority {
                Priority::Flexible => candidate.channel,
                Priority::Strict | Priority::Disabled => None,
            };
            // Stable releases come before prereleases, unless every prerelease is allowed.
            let unfinished = self.request.prerelease != Prerelease::Allow && version.stability() < Stability::Stable;
            let order = if lowest { Order::Up(version) } else { Order::Down(std::cmp::Reverse(version)) };

            (channel, unfinished, order)
        });
    }

    async fn get_dependencies(&self, solvable: SolvableId) -> Dependencies {
        let candidate = self.candidate(solvable);
        let requirements = candidate
            .release
            .requires(self.request.target.as_deref())
            .into_iter()
            .filter(|(name, _)| !is_platform(name) && *name != candidate.name)
            .map(|(name, range)| {
                let range =
                    if range == "self.version" { candidate.release.version.to_string() } else { range.to_owned() };

                ConditionalRequirement::from(self.requirement(name, &range))
            })
            .collect();

        Dependencies::Known(KnownDependencies { requirements, constrains: self.excluded_by(solvable) })
    }
}

/// Lowest first or highest first. One sort only ever holds one of the two.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Order {
    Up(Version),
    Down(std::cmp::Reverse<Version>),
}
