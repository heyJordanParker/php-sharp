//! The DNS records `Sharp.Net.Dns` looks up, on hickory-resolver.
//!
//! A lookup runs on the thread's event loop, as a database call does, so the other tasks go on meanwhile. Nothing it
//! learns is kept, so each lookup asks the name servers anew.
//!
//! A request is `dns`, a line, the record's type, a line, the longest the lookup takes in milliseconds, empty for none, a
//! line, the name servers' addresses with a comma between, empty for the system's, a line, then the name. Its answer
//! starts with `+`, then the fields of each record as `<length>:<bytes>`. It is `-` and the case of `DnsError` for a
//! lookup that failed, and `!` for a text that is no domain name.

use std::cell::RefCell;
use std::io::Write;
use std::mem::ManuallyDrop;
use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::OnceLock;
use std::time::Duration;

use hickory_resolver::Resolver;
use hickory_resolver::config::NameServerConfig;
use hickory_resolver::config::ResolveHosts;
use hickory_resolver::config::ResolverConfig;
use hickory_resolver::config::ResolverOpts;
use hickory_resolver::net::DnsError;
use hickory_resolver::net::NetError;
use hickory_resolver::net::runtime::TokioRuntimeProvider;
use hickory_resolver::proto::rr::Name;
use hickory_resolver::proto::rr::RData;
use hickory_resolver::proto::rr::RecordType;

use crate::database;
use crate::value::Text;

/// The port a name server listens on.
const PORT: u16 = 53;

/// Why a lookup gave no record, each a case of `DnsError`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The name doesn't exist, or has no record of the type.
    NotFound,
    /// No name server answered in time.
    Timeout,
    /// Each name server refused or failed.
    ServerFailure,
}

/// The fields of one record: an address, a name or a text alone, or each value of an `MX` or `SOA`.
pub type Fields = Vec<Vec<u8>>;

type Answer = Arc<OnceLock<Vec<u8>>>;

thread_local! {
    /// The lookups of this thread whose answers no one took yet.
    static LOOKUPS: RefCell<Vec<Option<Answer>>> = const { RefCell::new(Vec::new()) };
}

/// Starts the lookup `request` asks for, and gives its number.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_dns_start(request: ManuallyDrop<Text>) -> i64 {
    let request = request.to_vec();
    let given = Answer::default();
    let kept = Arc::clone(&given);
    database::run(async move {
        let answer = answer(&request).await;
        let _ = given.set(answer);
    });
    LOOKUPS.with_borrow_mut(|lookups| {
        let free = lookups.iter().position(Option::is_none).unwrap_or_else(|| {
            lookups.push(None);
            lookups.len() - 1
        });
        lookups[free] = Some(kept);

        free as i64
    })
}

/// Whether the lookup has its answer.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_dns_over(lookup: i64) -> bool {
    LOOKUPS.with_borrow(|lookups| lookups[lookup as usize].as_ref().is_none_or(|answer| answer.get().is_some()))
}

/// The answer of a lookup that is over, which its number then no longer names.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_dns_answer(lookup: i64) -> Text {
    let answer = LOOKUPS.with_borrow_mut(|lookups| lookups[lookup as usize].take());

    Text::new(answer.and_then(|answer| answer.get().cloned()).unwrap_or_else(|| b"-ServerFailure".to_vec()))
}

/// The answer to `request`, as the module says.
pub async fn answer(request: &[u8]) -> Vec<u8> {
    let Some((kind, limit, servers, name)) = read(request) else {
        return b"!".to_vec();
    };
    match lookup(name, kind, &servers, limit).await {
        Ok(records) => {
            let mut answer = b"+".to_vec();
            for field in records.iter().flatten() {
                let _ = write!(answer, "{}:", field.len());
                answer.extend_from_slice(field);
            }

            answer
        }
        Err(failure) => format!("-{failure:?}").into_bytes(),
    }
}

/// The type, the limit, the name servers and the name of `request`, or none when its name is no domain name.
fn read(request: &[u8]) -> Option<(RecordType, Option<Duration>, Vec<SocketAddr>, Name)> {
    let mut lines = request.strip_prefix(b"dns\n")?.splitn(4, |byte| *byte == b'\n');
    let mut line = || lines.next().and_then(|line| std::str::from_utf8(line).ok());
    let kind = line()?.parse().ok()?;
    let limit = line()?.parse().ok().map(Duration::from_millis);
    let servers = line()?
        .split(',')
        .filter(|server| !server.is_empty())
        .map(|server| server.parse::<IpAddr>().map(|address| SocketAddr::new(address, PORT)))
        .collect::<Result<_, _>>()
        .ok()?;

    Some((kind, limit, servers, domain(line()?)?))
}

/// The name `text` writes, whole, so no search domain of the system is added to it. Each label is 1 to 63 visible ASCII
/// characters, `_` among them, which a label such as `_dmarc` starts with.
#[must_use]
pub fn domain(text: &str) -> Option<Name> {
    let labels = text.strip_suffix('.').unwrap_or(text);
    if !labels.bytes().all(|byte| byte.is_ascii_graphic()) {
        return None;
    }

    Name::from_labels(labels.split('.').map(str::as_bytes)).ok()
}

/// Each record of the type that `name` has, as `servers` say, or the system's name servers when it is empty.
///
/// An alias is followed to the records of the name it stands for. The lookup ends within `limit`, or else within the
/// times hickory-resolver waits by default, or those `/etc/resolv.conf` sets for the system's name servers.
///
/// # Errors
///
/// Returns why there is no record.
pub async fn lookup(
    name: Name,
    kind: RecordType,
    servers: &[SocketAddr],
    limit: Option<Duration>,
) -> Result<Vec<Fields>, Failure> {
    let (servers, mut options) = if servers.is_empty() {
        system(&std::fs::read("/etc/resolv.conf").unwrap_or_default())
    } else {
        let mut options = ResolverOpts::default();
        options.use_hosts_file = ResolveHosts::Never;

        (servers.to_vec(), options)
    };
    options.cache_size = 0;
    if let Some(limit) = limit {
        options.timeout = limit;
    }
    let servers = servers.into_iter().map(|server| {
        let mut config = NameServerConfig::udp_and_tcp(server.ip());
        for connection in &mut config.connections {
            connection.port = server.port();
        }

        config
    });
    let config = ResolverConfig::from_parts(None, Vec::new(), servers.collect());
    let resolver = Resolver::builder_with_config(config, TokioRuntimeProvider::default())
        .with_options(options)
        .build()
        .map_err(|error| failure(&error))?;
    let asked = resolver.lookup(name, kind);
    let found = match limit {
        Some(limit) => tokio::time::timeout(limit, asked).await.map_err(|_| Failure::Timeout)?,
        None => asked.await,
    };
    let found = found.map_err(|error| failure(&error))?;
    let records: Vec<Fields> = found
        .answers()
        .iter()
        .filter(|record| record.record_type() == kind)
        .filter_map(|record| fields(&record.data))
        .collect();

    if records.is_empty() { Err(Failure::NotFound) } else { Ok(records) }
}

/// The name servers of a `resolv.conf` and the times it sets, as the C library reads them: with no name server in it, the
/// one on this computer.
fn system(written: &[u8]) -> (Vec<SocketAddr>, ResolverOpts) {
    // A line that can't be read is left out, as the C library does.
    let (read, _) = resolv_conf::Config::parse_with_errors(written);
    let mut servers: Vec<SocketAddr> =
        read.nameservers.iter().map(|server| SocketAddr::new(server.into(), PORT)).collect();
    if servers.is_empty() {
        servers.push(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), PORT));
    }
    let mut options = ResolverOpts::default();
    options.timeout = Duration::from_secs(u64::from(read.timeout));
    options.attempts = read.attempts as usize;
    options.edns0 = read.edns0;

    (servers, options)
}

fn failure(error: &NetError) -> Failure {
    match error {
        NetError::Dns(DnsError::NoRecordsFound(_)) => Failure::NotFound,
        NetError::Timeout => Failure::Timeout,
        _ => Failure::ServerFailure,
    }
}

/// The fields of a record of a type `Dns` looks up.
fn fields(data: &RData) -> Option<Fields> {
    let number = |value: i64| value.to_string().into_bytes();

    Some(match data {
        RData::A(address) => vec![address.to_string().into_bytes()],
        RData::AAAA(address) => vec![address.to_string().into_bytes()],
        RData::CNAME(target) => vec![written(target)],
        RData::NS(server) => vec![written(server)],
        // A text longer than 255 bytes is sent in parts, which are one text.
        RData::TXT(text) => vec![String::from_utf8_lossy(&text.txt_data.concat()).into_owned().into_bytes()],
        RData::MX(mail) => vec![number(mail.preference.into()), written(&mail.exchange)],
        RData::SOA(zone) => vec![
            written(&zone.mname),
            written(&zone.rname),
            number(zone.serial.into()),
            number(zone.refresh.into()),
            number(zone.retry.into()),
            number(zone.expire.into()),
            number(zone.minimum.into()),
        ],
        _ => return None,
    })
}

/// A name as people write it, without the dot that ends it, but for the root, which is that dot.
fn written(name: &Name) -> Vec<u8> {
    let text = name.to_ascii();
    let plain = text.strip_suffix('.').filter(|plain| !plain.is_empty()).unwrap_or(&text);

    plain.as_bytes().to_vec()
}
