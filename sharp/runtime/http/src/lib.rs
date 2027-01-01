//! The HTTP client behind `Sharp.Net.Http`, on hyper and rustls.
//!
//! [`HttpClient::send`] sends a [`Call`] and gives its whole answer. [`HttpClient::run`] is the same client for PHP#
//! code, which names what it wants in one byte string, as `wire` says: a call in one step, or an exchange whose body it
//! writes and whose answer it reads a part at a time.
//!
//! Each call runs on the tokio runtime that polls it, and one client serves a whole process, so its connections are
//! kept for every thread's next call.

mod body;
mod connect;
mod exchange;
mod race;
mod redirect;
mod wire;

use std::error::Error;
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;

use bytes::Bytes;
use hyper::HeaderMap;
use hyper::Response;
use hyper::body::Incoming;
use hyper::header::PROXY_AUTHORIZATION;
use rustls::RootCertStore;
use tokio::sync::oneshot;
use tokio::time::Instant;

use body::Body;
use body::Download;
use body::Limits;
use connect::CONNECT;
use connect::Connect;
use connect::NoConnection;
use connect::Pools;
use exchange::Exchanges;

/// The clients with a proxy or TLS settings of their own that keep their connections, the one used last at the end.
const KEPT_CLIENTS: usize = 32;

/// One request, and how it is sent.
#[derive(Debug, Clone, Default)]
pub struct Call {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
    /// The longest the whole call takes, its connection, its redirects and its answer's body included.
    pub timeout: Option<Duration>,
    /// The longest the server stays silent once the request is sent.
    pub read_timeout: Option<Duration>,
    /// The longest one connection takes to open: the name lookup, TCP, the proxy's tunnel and TLS.
    pub connect_timeout: Option<Duration>,
    /// Where the request connects in place of looking up the URL's host.
    pub address: Option<IpAddr>,
    /// The redirects it follows at most, 0 for none.
    pub redirects: usize,
    pub proxy: Option<Proxy>,
    pub tls: Tls,
}

/// The proxy a request goes through, `http://host:port`, and the `Proxy-Authorization` it is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proxy {
    pub url: String,
    pub authorization: Option<String>,
}

/// What a request's TLS trusts beside the system's authorities, and the certificate it shows, each as PEM and empty for
/// none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tls {
    pub roots: Vec<u8>,
    pub certificate: Vec<u8>,
    pub key: Vec<u8>,
}

/// The whole answer of a call.
#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Bytes,
}

/// A client's proxy and TLS settings, which its kept connections were opened with.
type Settings = (Option<Proxy>, Tls);

pub struct HttpClient {
    /// The system's authorities, which every connection trusts.
    roots: RootCertStore,
    plain: Arc<Pools>,
    set: Mutex<Vec<(Settings, Arc<Pools>)>>,
    exchanges: Exchanges,
}

impl HttpClient {
    /// Reads the system's authorities, or the ones `SSL_CERT_FILE` names.
    ///
    /// # Errors
    ///
    /// Returns a message when rustls refuses the settings of every connection.
    pub fn new() -> Result<Self, String> {
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        let plain = Arc::new(Pools::new(&roots, None, &Tls::default())?);

        Ok(Self { roots, plain, set: Mutex::default(), exchanges: Exchanges::default() })
    }

    /// Sends `call` and gives its whole answer.
    ///
    /// # Errors
    ///
    /// Returns why the call failed, with its URL.
    pub async fn send(&self, call: Call) -> Result<Answer, String> {
        let failure = failure_of(&call.url);
        let started = self.start(call, None).await?;

        started.whole().await.map_err(|error| format!("{failure}{error}"))
    }

    /// Sends `call`, its body from `upload` when it is given, and gives its answer once the headers are there.
    async fn start(&self, mut call: Call, upload: Option<body::Parts>) -> Result<Started, String> {
        let failure = failure_of(&call.url);
        let limits =
            Limits { total: call.timeout.map(|limit| (Instant::now() + limit, limit)), read: call.read_timeout };
        let pools = self.pools(&call).map_err(|error| format!("{failure}{error}"))?;
        let response =
            limits.whole(follow(&pools, &mut call, upload)).await.map_err(|error| format!("{failure}{error}"))?;
        let (head, body) = response.into_parts();

        Ok(Started { status: head.status.as_u16(), headers: head.headers, download: Download::new(body, limits) })
    }

    /// The connections a call with these settings may use.
    fn pools(&self, call: &Call) -> Result<Arc<Pools>, String> {
        let settings = (call.proxy.clone(), call.tls.clone());
        if settings == (None, Tls::default()) {
            return Ok(Arc::clone(&self.plain));
        }
        let mut set = lock(&self.set);
        let pools = match set.iter().position(|(held, _)| *held == settings) {
            Some(at) => set.remove(at).1,
            None => Arc::new(Pools::new(&self.roots, call.proxy.as_ref(), &call.tls)?),
        };
        if set.len() == KEPT_CLIENTS {
            set.remove(0);
        }
        set.push((settings, Arc::clone(&pools)));

        Ok(pools)
    }
}

/// An answer whose headers are there, and whose body is still to read.
struct Started {
    status: u16,
    headers: HeaderMap,
    download: Download,
}

impl Started {
    async fn whole(mut self) -> Result<Answer, String> {
        let body = self.download.whole().await?;

        Ok(Answer { status: self.status, headers: self.headers, body })
    }
}

/// How a failure of a call to `url` starts.
fn failure_of(url: &str) -> String {
    format!("Http.send: {url} failed: ")
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sends the request and, where it follows redirects, each request a redirect asks for.
async fn follow(pools: &Pools, call: &mut Call, mut upload: Option<body::Parts>) -> Result<Response<Incoming>, String> {
    let mut followed = 0;
    loop {
        let streamed = upload.is_some();
        let response = request(pools, call, upload.take()).await?;
        if followed == call.redirects {
            return Ok(response);
        }
        let Some(next) = redirect::next(call, &response) else {
            return Ok(response);
        };
        // A streamed body is gone once it is sent, so a redirect that asks for it again is the caller's to follow.
        if next.keeps_body && streamed {
            return Ok(response);
        }
        next.apply(call);
        followed += 1;
    }
}

async fn request(pools: &Pools, call: &Call, upload: Option<body::Parts>) -> Result<Response<Incoming>, String> {
    let mut request = hyper::Request::builder().method(call.method.as_str()).uri(call.url.as_str());
    for (name, value) in &call.headers {
        request = request.header(name.as_str(), value.as_str());
    }
    // A tunnel carries the proxy's authorization itself, and the server behind it never sees it.
    if let Some(authorization) = call.proxy.as_ref().and_then(|proxy| proxy.authorization.as_ref())
        && call.url.starts_with("http:")
    {
        request = request.header(PROXY_AUTHORIZATION, authorization.as_str());
    }
    let (sent, when_sent) = oneshot::channel();
    let body = Body::new(upload.map_or_else(|| body::Source::Whole(call.body.clone()), body::Source::Parts), sent);
    let request = request.body(body).map_err(|error| error.to_string())?;
    let connect = Connect { address: call.address, limit: call.connect_timeout };
    let response = CONNECT.scope(connect, pools.of(connect).request(request));
    let response = match call.read_timeout {
        Some(limit) => {
            let silent = async {
                // The sender goes with the body, once the last of it is sent.
                let _ = when_sent.await;
                tokio::time::sleep(limit).await;
            };

            race::first(response, silent).await.ok_or_else(|| body::silent(limit))?
        }
        None => response.await,
    };

    response.map_err(|error| describe(&error))
}

/// The error with each of its causes, or the connect limit alone when it is what ended the call.
fn describe(error: &(dyn Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        if cause.is::<NoConnection>() {
            return cause.to_string();
        }
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }

    text
}
