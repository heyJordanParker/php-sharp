use std::net::IpAddr;
use std::path::Path;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

/// The `[server]` table: the address php-http listens on, the certificate it serves HTTPS with, and the limits it serves
/// with. `mago compile` writes it, each
/// default filled in, as `server.json` into the build it publishes, which php-http reads as it starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct ServerConfiguration {
    /// The address php-http listens on, which its `--listen` flag overrides. With neither, port 3000 of 127.0.0.1, and
    /// `sharp run` and `sharp watch` take the next free port when 3000 is taken.
    pub listen: Option<String>,

    /// The largest request body, in bytes: past it, 413.
    pub max_request_body_size: u64,

    /// The most bytes a request's head holds: past it, 431.
    pub max_request_headers_total_size: u64,

    /// The most header fields a request's head holds: past it, 431.
    pub max_request_header_count: u64,

    /// The most bytes a request line holds: past it, 414.
    pub max_request_line_size: u64,

    /// How long, in seconds, a connection waits for its next request's first byte before it closes.
    pub keep_alive_timeout: u64,

    /// How long, in seconds, a request's head may take to arrive from its first byte: slower, 408.
    pub request_headers_timeout: u64,

    /// The slowest a request's body may arrive, in bytes a second, after a grace of 5 seconds: slower, 408.
    pub min_request_body_data_rate: u64,

    /// The slowest a client may read a response, in bytes a second, after a grace of 5 seconds: slower, its connection
    /// closes.
    pub min_response_data_rate: u64,

    /// How long, in seconds, a request may run, none when no limit applies.
    pub request_timeout: Option<u64>,

    /// How long, in seconds, the requests in flight at SIGTERM or SIGINT may run before php-http cuts them and exits 1.
    pub shutdown_timeout: u64,

    /// The memory php-http's workers share, in bytes: a request that takes it past this answers 500. None takes three
    /// quarters of the container's memory limit, else of the machine's memory.
    pub heap_hard_limit: Option<u64>,

    /// The addresses of the proxies php-http trusts to forward a request: from one of them, `X-Forwarded-For` and
    /// `X-Forwarded-Proto` name the client's address and scheme, as ASP.NET Core's `KnownProxies` does.
    pub known_proxies: Vec<String>,

    /// The networks, each as an address and a prefix length in CIDR form, whose addresses php-http trusts as it trusts
    /// `known-proxies`, as ASP.NET Core's `KnownNetworks` does.
    pub known_networks: Vec<String>,

    /// The most `X-Forwarded-For` and `X-Forwarded-Proto` entries php-http applies to a request, each proxy it passes
    /// over costing one, as ASP.NET Core's `ForwardLimit` does.
    pub forward_limit: u64,

    /// The certificate php-http serves HTTPS with on `listen`, none for plain HTTP.
    pub certificate: Option<CertificateConfiguration>,
}

/// The `[server.certificate]` table: the PEM files of the certificate chain and its private key, each relative to the
/// project's root, which `mago compile` writes into `server.json` as absolute paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct CertificateConfiguration {
    /// The certificate chain, leaf first.
    pub path: PathBuf,

    /// The certificate's private key.
    pub key_path: PathBuf,
}

impl Default for ServerConfiguration {
    fn default() -> Self {
        Self {
            listen: None,
            max_request_body_size: 30_000_000,
            max_request_headers_total_size: 32 * 1024,
            max_request_header_count: 100,
            max_request_line_size: 8 * 1024,
            keep_alive_timeout: 130,
            request_headers_timeout: 30,
            min_request_body_data_rate: 240,
            min_response_data_rate: 240,
            request_timeout: None,
            shutdown_timeout: 30,
            heap_hard_limit: None,
            known_proxies: vec!["127.0.0.1".to_owned(), "::1".to_owned()],
            known_networks: Vec::new(),
            forward_limit: 1,
            certificate: None,
        }
    }
}

impl ServerConfiguration {
    /// Refuses a size, count, duration or data rate of 0, naming its key, as an extension host's `request-timeout-ms`
    /// of 0 is refused, so php-http reads only positive limits, and resolves the certificate's files from `workspace`,
    /// the project's root.
    pub(super) fn normalize(&mut self, workspace: &Path) -> Result<(), String> {
        if let Some(certificate) = &mut self.certificate {
            certificate.path = workspace.join(&certificate.path);
            certificate.key_path = workspace.join(&certificate.key_path);
        }
        let limits = [
            ("max-request-body-size", Some(self.max_request_body_size)),
            ("max-request-headers-total-size", Some(self.max_request_headers_total_size)),
            ("max-request-header-count", Some(self.max_request_header_count)),
            ("max-request-line-size", Some(self.max_request_line_size)),
            ("keep-alive-timeout", Some(self.keep_alive_timeout)),
            ("request-headers-timeout", Some(self.request_headers_timeout)),
            ("min-request-body-data-rate", Some(self.min_request_body_data_rate)),
            ("min-response-data-rate", Some(self.min_response_data_rate)),
            ("request-timeout", self.request_timeout),
            ("shutdown-timeout", Some(self.shutdown_timeout)),
            ("heap-hard-limit", self.heap_hard_limit),
            ("forward-limit", Some(self.forward_limit)),
        ];
        if let Some((key, _)) = limits.into_iter().find(|(_, limit)| *limit == Some(0)) {
            return Err(format!("server `{key}` must be greater than zero"));
        }
        if let Some(proxy) = self.known_proxies.iter().find(|proxy| proxy.parse::<IpAddr>().is_err()) {
            return Err(format!("server `known-proxies` holds `{proxy}`, which is not an IP address"));
        }
        match self.known_networks.iter().find(|network| !is_network(network)) {
            Some(network) => Err(format!(
                "server `known-networks` holds `{network}`, which is not a network in CIDR form, as `10.0.0.0/8`"
            )),
            None => Ok(()),
        }
    }
}

/// Whether `text` is an IP address, a `/`, and a prefix length the address's family holds.
fn is_network(text: &str) -> bool {
    let Some((address, length)) = text.split_once('/') else { return false };
    let Ok(address) = address.parse::<IpAddr>() else { return false };
    let longest = if address.is_ipv4() { 32 } else { 128 };
    length.parse::<u8>().is_ok_and(|length| length <= longest)
}
