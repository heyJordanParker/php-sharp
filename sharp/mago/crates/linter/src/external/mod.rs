//! Worker-backed custom linter rules.
//!
//! A host is queried once for immutable rule metadata. Linting then sends one
//! coarse-grained request per file and extension, containing source text, a
//! stable flat syntax tree, comments, and resolved names. Node callbacks are
//! dispatched inside the worker rather than crossing into PHP one node at a time.

use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use mago_database::file::File;
use mago_extension::Host;
use mago_extension::RuleTimes;
use mago_extension::Value;
use mago_extension::WorkerError;
use mago_hash::HashSet;
use mago_hash::HashSetExt;
use mago_names::ResolvedNames;
use mago_php_version::PHPVersion;
use mago_reporting::IssueCollection;
use mago_reporting::Level;
use mago_syntax::cst::NodeKind;
use mago_syntax::cst::Program;

use crate::rule::AnyRule;
use crate::settings::Settings;

pub use error::ExternalLintError;
use protocol::Registration;

mod error;
pub mod protocol;

const SLOW_FILE_THRESHOLD: Duration = Duration::from_millis(10);

#[derive(Debug, Default)]
struct ExternalLintTelemetry {
    files: AtomicU64,
    backend_checks: AtomicU64,
    inactive_backends: AtomicU64,
    unmatched_backends: AtomicU64,
    requests: AtomicU64,
    errors: AtomicU64,
    active_rules: AtomicU64,
    targets: AtomicU64,
    nodes: AtomicU64,
    names: AtomicU64,
    trivia: AtomicU64,
    issues: AtomicU64,
    request_fields: AtomicU64,
    response_fields: AtomicU64,
    encode_ns: AtomicU64,
    snapshot_ns: AtomicU64,
    serialization_ns: AtomicU64,
    ipc_ns: AtomicU64,
    decode_ns: AtomicU64,
    total_ns: AtomicU64,
}

/// Metadata advertised for one custom linter rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalRule {
    /// Globally unique issue code reported by the rule.
    pub code: String,
    /// Human-readable rule name.
    pub name: String,
    /// Short rule description.
    pub description: String,
    /// Severity assigned to issues reported by this rule.
    pub default_level: Level,
    /// Whether the rule runs when no `--only` filter is present.
    pub default_enabled: bool,
    /// CST node kinds subscribed to by the rule.
    pub targets: Vec<NodeKind>,
}

/// Metadata advertised by one extension host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalExtension {
    pub identifier: String,
    pub name: String,
    pub version: String,
    pub rules: Vec<ExternalRule>,
}

pub(crate) trait LinterTransport: std::fmt::Debug + Send + Sync {
    fn broadcast(&self, payload: &[Value]) -> Result<Vec<Value>, WorkerError>;
    /// Sends one lint request, named by `running` for its deadline's error.
    fn request(&self, payload: Vec<Value>, running: &dyn std::fmt::Display) -> Result<Vec<Value>, WorkerError>;
}

impl LinterTransport for Host {
    fn broadcast(&self, payload: &[Value]) -> Result<Vec<Value>, WorkerError> {
        Self::broadcast(self, payload)
    }

    fn request(&self, payload: Vec<Value>, running: &dyn std::fmt::Display) -> Result<Vec<Value>, WorkerError> {
        Self::request(self, payload, Some(running), &mut |_: &[Value]| {
            Err(b"a linter rule queries no codebase".to_vec())
        })
    }
}

#[derive(Debug)]
struct Backend<T> {
    transport: Arc<T>,
    registration: Registration,
    default_plan: ActiveRulePlan,
}

#[derive(Debug)]
struct ActiveRulePlan {
    indices: Box<[u16]>,
    targets: [bool; NodeKind::COUNT],
}

impl ActiveRulePlan {
    fn build(rules: &[ExternalRule], enabled: impl Fn(&ExternalRule) -> bool) -> Result<Self, ExternalLintError> {
        let mut indices = Vec::new();
        let mut targets = [false; NodeKind::COUNT];
        for (index, rule) in rules.iter().enumerate().filter(|(_, rule)| enabled(rule)) {
            let index = u16::try_from(index).map_err(|_| {
                ExternalLintError::Protocol("worker registered more than 65,536 linter rules".to_string())
            })?;
            indices.push(index);
            for target in &rule.targets {
                targets[*target as usize] = true;
            }
        }

        Ok(Self { indices: indices.into_boxed_slice(), targets })
    }
}

/// A set of custom linter rules backed by one or more extension hosts.
#[derive(Debug)]
pub struct ExternalLinter<T = Host> {
    backends: Box<[Backend<T>]>,
    extensions: Box<[ExternalExtension]>,
    trace_enabled: bool,
    telemetry: ExternalLintTelemetry,
    started_at: Option<Instant>,
    rule_times: RuleTimes,
}

impl ExternalLinter<Host> {
    /// Discovers and validates the rules each extension host exposes. Extension identifiers and rule codes must be
    /// unique across hosts.
    ///
    /// # Errors
    ///
    /// Returns an error if a worker fails, sends malformed metadata, or conflicts with another extension.
    pub fn initialize(
        hosts: impl IntoIterator<Item = Host>,
        php_version: PHPVersion,
    ) -> Result<Self, ExternalLintError> {
        let linter = Self::initialize_transports(hosts.into_iter().map(Arc::new), php_version)?;
        for backend in &linter.backends {
            if backend.registration.has_worker_reducer {
                backend.transport.enable_worker_reduction();
            }
        }

        Ok(linter)
    }
}

impl<T> ExternalLinter<T> {
    /// Returns metadata for every registered extension.
    #[must_use]
    pub fn extensions(&self) -> &[ExternalExtension] {
        &self.extensions
    }

    /// Returns whether an external rule uses `code`.
    #[must_use]
    pub fn contains_rule(&self, code: &str) -> bool {
        self.extensions.iter().any(|extension| extension.rules.iter().any(|rule| rule.code == code))
    }
}

impl<T> ExternalLinter<T> {
    pub(crate) fn lint<'arena>(
        &self,
        file: &File,
        program: &Program<'arena>,
        resolved_names: &ResolvedNames<'arena>,
        only: Option<&[String]>,
    ) -> Result<IssueCollection, ExternalLintError>
    where
        T: LinterTransport,
    {
        let trace_start = self.trace_enabled.then(Instant::now);
        let mut file_encode_ns = 0u64;
        let mut file_ipc_ns = 0u64;
        let mut file_decode_ns = 0u64;
        let mut file_requests = 0u64;
        let mut file_issues = 0u64;
        let mut file_request_fields = 0u64;
        let mut file_targets = 0u64;
        let mut file_nodes = 0u64;
        if self.trace_enabled {
            self.telemetry.files.fetch_add(1, Ordering::Relaxed);
        }
        let mut issues = IssueCollection::new();
        for backend in &self.backends {
            if self.trace_enabled {
                self.telemetry.backend_checks.fetch_add(1, Ordering::Relaxed);
            }
            let selected_plan = only
                .map(|codes| {
                    ActiveRulePlan::build(&backend.registration.rules, |rule| {
                        codes.iter().any(|code| code == &rule.code)
                    })
                })
                .transpose()?;
            let plan = selected_plan.as_ref().unwrap_or(&backend.default_plan);
            let active_rule_indices = &plan.indices;

            if active_rule_indices.is_empty() {
                if self.trace_enabled {
                    self.telemetry.inactive_backends.fetch_add(1, Ordering::Relaxed);
                }
                continue;
            }

            let encode_start = self.trace_enabled.then(Instant::now);
            let request = protocol::encode_lint_request(
                file,
                program,
                resolved_names,
                active_rule_indices,
                &plan.targets,
                self.rule_times.asked(),
                self.trace_enabled,
            );
            if let Some(start) = encode_start {
                let elapsed = duration_nanos(start.elapsed());
                file_encode_ns = file_encode_ns.saturating_add(elapsed);
                self.telemetry.encode_ns.fetch_add(elapsed, Ordering::Relaxed);
            }
            let Some(request) = request.inspect_err(|_| {
                if self.trace_enabled {
                    self.telemetry.errors.fetch_add(1, Ordering::Relaxed);
                }
            })?
            else {
                if self.trace_enabled {
                    self.telemetry.unmatched_backends.fetch_add(1, Ordering::Relaxed);
                }
                continue;
            };
            if self.trace_enabled {
                self.telemetry.requests.fetch_add(1, Ordering::Relaxed);
                self.telemetry.active_rules.fetch_add(active_rule_indices.len() as u64, Ordering::Relaxed);
                self.telemetry.targets.fetch_add(request.targets as u64, Ordering::Relaxed);
                self.telemetry.nodes.fetch_add(request.nodes as u64, Ordering::Relaxed);
                self.telemetry.names.fetch_add(request.names as u64, Ordering::Relaxed);
                self.telemetry.trivia.fetch_add(request.trivia as u64, Ordering::Relaxed);
                self.telemetry.request_fields.fetch_add(request.payload.len() as u64, Ordering::Relaxed);
                self.telemetry.snapshot_ns.fetch_add(duration_nanos(request.snapshot_duration), Ordering::Relaxed);
                self.telemetry
                    .serialization_ns
                    .fetch_add(duration_nanos(request.serialization_duration), Ordering::Relaxed);
                file_requests += 1;
                file_request_fields = file_request_fields.saturating_add(request.payload.len() as u64);
                file_targets = file_targets.saturating_add(request.targets as u64);
                file_nodes = file_nodes.saturating_add(request.nodes as u64);
            }
            let ipc_start = self.trace_enabled.then(Instant::now);
            // A lint request runs one file's rules, so Mago names them and the worker sends no progress for it.
            let response = backend
                .transport
                .request(request.payload, &format_args!("the linter rules of {}", mago_bytes::BytesDisplay(&file.name)))
                .inspect_err(|_| {
                    if self.trace_enabled {
                        self.telemetry.errors.fetch_add(1, Ordering::Relaxed);
                    }
                })?;
            if let Some(start) = ipc_start {
                let elapsed = duration_nanos(start.elapsed());
                file_ipc_ns = file_ipc_ns.saturating_add(elapsed);
                self.telemetry.ipc_ns.fetch_add(elapsed, Ordering::Relaxed);
                self.telemetry.response_fields.fetch_add(response.len() as u64, Ordering::Relaxed);
            }
            let decode_start = self.trace_enabled.then(Instant::now);
            let (backend_issues, rule_times) =
                protocol::decode_lint_response(&response, file, &backend.registration.rules, active_rule_indices)
                    .inspect_err(|_| {
                        if self.trace_enabled {
                            self.telemetry.errors.fetch_add(1, Ordering::Relaxed);
                        }
                    })?;
            self.rule_times.record(rule_times, Some(&file.name));
            if let Some(start) = decode_start {
                let elapsed = duration_nanos(start.elapsed());
                file_decode_ns = file_decode_ns.saturating_add(elapsed);
                self.telemetry.decode_ns.fetch_add(elapsed, Ordering::Relaxed);
                self.telemetry.issues.fetch_add(backend_issues.len() as u64, Ordering::Relaxed);
                file_issues = file_issues.saturating_add(backend_issues.len() as u64);
            }
            issues.extend(backend_issues);
        }

        if let Some(start) = trace_start {
            let elapsed = start.elapsed();
            self.telemetry.total_ns.fetch_add(duration_nanos(elapsed), Ordering::Relaxed);
            if elapsed >= SLOW_FILE_THRESHOLD {
                tracing::trace!(
                    file = %mago_bytes::BytesDisplay(&file.name),
                    elapsed = ?elapsed,
                    requests = file_requests,
                    issues = file_issues,
                    request_fields = file_request_fields,
                    targets = file_targets,
                    nodes = file_nodes,
                    encode_ms = nanos_millis(file_encode_ns),
                    ipc_ms = nanos_millis(file_ipc_ns),
                    decode_ms = nanos_millis(file_decode_ns),
                    "Slow external linter file completed."
                );
            }
        }

        Ok(issues)
    }

    fn initialize_transports(
        transports: impl IntoIterator<Item = Arc<T>>,
        php_version: PHPVersion,
    ) -> Result<Self, ExternalLintError>
    where
        T: LinterTransport,
    {
        let trace_enabled = tracing::enabled!(tracing::Level::TRACE);
        let started_at = trace_enabled.then(Instant::now);
        tracing::trace!(php_version = %php_version, "Initializing external linter registrations.");
        let describe = protocol::encode_describe_request(php_version);
        let mut backends = Vec::new();
        let mut extensions = Vec::new();
        let mut extension_identifiers = HashSet::new();
        let native_settings = Settings { php_version, ..Settings::default() };
        let mut rule_codes = AnyRule::get_all_for(&native_settings, None, true)
            .into_iter()
            .map(|(rule, _)| rule.code().to_string())
            .collect::<HashSet<_>>();

        for (backend_index, transport) in transports.into_iter().enumerate() {
            let backend_start = trace_enabled.then(Instant::now);
            tracing::trace!(
                backend = backend_index,
                request_fields = describe.len(),
                "Describing external linter backend."
            );
            let response = transport.broadcast(&describe)?;
            let registration = protocol::decode_registration(&response)?;

            for extension in &registration.extensions {
                if !extension_identifiers.insert(extension.identifier.to_ascii_lowercase()) {
                    return Err(ExternalLintError::DuplicateExtension(extension.identifier.clone()));
                }
            }

            for rule in &registration.rules {
                if !rule_codes.insert(rule.code.clone()) {
                    return Err(ExternalLintError::DuplicateRule(rule.code.clone()));
                }
            }

            extensions.extend(registration.extensions.iter().cloned());
            if let Some(start) = backend_start {
                tracing::trace!(
                    backend = backend_index,
                    response_fields = response.len(),
                    extensions = registration.extensions.len(),
                    rules = registration.rules.len(),
                    elapsed = ?start.elapsed(),
                    "External linter backend registered."
                );
            }
            let default_plan = ActiveRulePlan::build(&registration.rules, |rule| rule.default_enabled)?;
            backends.push(Backend { transport, registration, default_plan });
        }

        let linter = Self {
            backends: backends.into_boxed_slice(),
            extensions: extensions.into_boxed_slice(),
            trace_enabled,
            telemetry: ExternalLintTelemetry::default(),
            started_at,
            rule_times: RuleTimes::new(),
        };
        if let Some(start) = started_at {
            tracing::trace!(
                backends = linter.backends.len(),
                extensions = linter.extensions.len(),
                rules = linter.extensions.iter().map(|extension| extension.rules.len()).sum::<usize>(),
                elapsed = ?start.elapsed(),
                "External linter initialized."
            );
        }

        Ok(linter)
    }
}

impl<T> Drop for ExternalLinter<T> {
    fn drop(&mut self) {
        if !self.trace_enabled {
            return;
        }

        let files = self.telemetry.files.load(Ordering::Relaxed);
        let requests = self.telemetry.requests.load(Ordering::Relaxed);
        tracing::trace!(
            files,
            backend_checks = self.telemetry.backend_checks.load(Ordering::Relaxed),
            inactive_backends = self.telemetry.inactive_backends.load(Ordering::Relaxed),
            unmatched_backends = self.telemetry.unmatched_backends.load(Ordering::Relaxed),
            requests,
            errors = self.telemetry.errors.load(Ordering::Relaxed),
            issues = self.telemetry.issues.load(Ordering::Relaxed),
            "External linter dispatch summary."
        );
        tracing::trace!(
            active_rules = self.telemetry.active_rules.load(Ordering::Relaxed),
            targets = self.telemetry.targets.load(Ordering::Relaxed),
            nodes = self.telemetry.nodes.load(Ordering::Relaxed),
            resolved_names = self.telemetry.names.load(Ordering::Relaxed),
            trivia = self.telemetry.trivia.load(Ordering::Relaxed),
            request_fields = self.telemetry.request_fields.load(Ordering::Relaxed),
            response_fields = self.telemetry.response_fields.load(Ordering::Relaxed),
            "External linter snapshot summary."
        );
        tracing::trace!(
            encode_ms = nanos_millis(self.telemetry.encode_ns.load(Ordering::Relaxed)),
            snapshot_ms = nanos_millis(self.telemetry.snapshot_ns.load(Ordering::Relaxed)),
            serialization_ms = nanos_millis(self.telemetry.serialization_ns.load(Ordering::Relaxed)),
            ipc_ms = nanos_millis(self.telemetry.ipc_ns.load(Ordering::Relaxed)),
            decode_ms = nanos_millis(self.telemetry.decode_ns.load(Ordering::Relaxed)),
            total_worker_cpu_ms = nanos_millis(self.telemetry.total_ns.load(Ordering::Relaxed)),
            average_file_micros = average_micros(self.telemetry.total_ns.load(Ordering::Relaxed), files),
            average_request_micros = average_micros(self.telemetry.ipc_ns.load(Ordering::Relaxed), requests),
            lifetime = ?self.started_at.map(|start| start.elapsed()).unwrap_or_default(),
            "External linter timing summary."
        );
    }
}

fn duration_nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

#[allow(clippy::cast_precision_loss, clippy::float_arithmetic)]
fn nanos_millis(nanos: u64) -> f64 {
    nanos as f64 / 1_000_000.0
}

fn average_micros(nanos: u64, count: u64) -> u64 {
    nanos.checked_div(count).unwrap_or(0) / 1_000
}
