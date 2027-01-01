//! How a connection opens: TCP to the URL's host, to an address the request names or to a proxy, then TLS, all within
//! the connect limit.

use std::error::Error;
use std::fmt;
use std::future::Future;
use std::net::IpAddr;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::Context;
use std::task::Poll;
use std::time::Duration;

use hyper::Uri;
use hyper::rt::Read;
use hyper::rt::ReadBufCursor;
use hyper::rt::Write;
use hyper_rustls::HttpsConnector;
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::Connected;
use hyper_util::client::legacy::connect::Connection;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use hyper_util::rt::TokioIo;
use hyper_util::rt::TokioTimer;
use rustls::ClientConfig;
use rustls::RootCertStore;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::PrivateKeyDer;
use rustls::pki_types::pem::PemObject;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tower_service::Service;

use crate::Proxy;
use crate::Tls;
use crate::body::Body;

/// The longest head a proxy may answer a tunnel's request with.
const TUNNEL_HEAD: usize = 16 * 1024;

/// How the request being sent connects, which the connector reads as hyper asks it for a connection.
#[derive(Clone, Copy)]
pub(crate) struct Connect {
    pub(crate) address: Option<IpAddr>,
    pub(crate) limit: Option<Duration>,
}

tokio::task_local! {
    pub(crate) static CONNECT: Connect;
}

/// The connections of every request with the same proxy and TLS settings.
pub(crate) struct Pools {
    /// Keeps each connection for the next request to its scheme and host.
    kept: Client<Limited, Body>,
    /// Keeps none, for a request that names its address, so no checked address serves another request.
    fresh: Client<Limited, Body>,
}

impl Pools {
    pub(crate) fn new(roots: &RootCertStore, proxy: Option<&Proxy>, tls: &Tls) -> Result<Self, String> {
        let mut tcp = HttpConnector::new();
        tcp.enforce_http(false);
        let proxy = proxy
            .map(|proxy| {
                let uri = proxy.url.parse::<Uri>().map_err(|error| format!("the proxy's URL: {error}"))?;

                Ok::<_, String>(Arc::new(Hop { uri, authorization: proxy.authorization.clone() }))
            })
            .transpose()?;
        let connector = Limited(
            HttpsConnectorBuilder::new()
                .with_tls_config(settings(roots, tls)?)
                .https_or_http()
                .enable_http1()
                .enable_http2()
                .wrap_connector(Routed { tcp, proxy }),
        );

        Ok(Self {
            kept: Client::builder(TokioExecutor::new()).pool_timer(TokioTimer::new()).build(connector.clone()),
            fresh: Client::builder(TokioExecutor::new()).pool_max_idle_per_host(0).build(connector),
        })
    }

    pub(crate) fn of(&self, connect: Connect) -> &Client<Limited, Body> {
        match connect.address {
            Some(_) => &self.fresh,
            None => &self.kept,
        }
    }
}

/// TLS that trusts `roots` and the request's own, and shows its certificate when it names one.
fn settings(roots: &RootCertStore, tls: &Tls) -> Result<ClientConfig, String> {
    let mut roots = roots.clone();
    for root in certificates(&tls.roots, "roots")? {
        roots.add(root).map_err(|error| format!("TlsOptions: a certificate of `roots` can't be trusted: {error}"))?;
    }
    // ring, the one provider linked here, has no post-quantum algorithms, which rustls 0.23.48 deprecates it for.
    // sharp/mago's lock holds an older rustls that doesn't, so this is no `expect`.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let trusting = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| error.to_string())?
        .with_root_certificates(roots);
    if tls.certificate.is_empty() {
        return Ok(trusting.with_no_client_auth());
    }
    let key = PrivateKeyDer::from_pem_slice(&tls.key)
        .map_err(|error| format!("TlsOptions: `privateKey` holds no private key in PEM: {error}"))?;

    trusting
        .with_client_auth_cert(certificates(&tls.certificate, "certificate")?, key)
        .map_err(|error| format!("TlsOptions: `certificate` and `privateKey` don't go together: {error}"))
}

/// The certificates `pem` holds, at least one unless it is empty.
fn certificates(pem: &[u8], name: &str) -> Result<Vec<CertificateDer<'static>>, String> {
    let read = CertificateDer::pem_slice_iter(pem)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("TlsOptions: `{name}` holds no certificate in PEM: {error}"))?;
    if read.is_empty() && !pem.is_empty() {
        return Err(format!("TlsOptions: `{name}` holds no certificate in PEM"));
    }

    Ok(read)
}

type BoxError = Box<dyn Error + Send + Sync>;
type Connecting<T> = Pin<Box<dyn Future<Output = Result<T, BoxError>> + Send>>;

/// The connect limit, around TLS, around the route, around TCP.
#[derive(Clone)]
pub(crate) struct Limited(HttpsConnector<Routed>);

impl Service<Uri> for Limited {
    type Response = <HttpsConnector<Routed> as Service<Uri>>::Response;
    type Error = BoxError;
    type Future = Connecting<Self::Response>;

    fn poll_ready(&mut self, context: &mut Context<'_>) -> Poll<Result<(), BoxError>> {
        self.0.poll_ready(context)
    }

    fn call(&mut self, uri: Uri) -> Self::Future {
        let limit = CONNECT.try_with(|connect| connect.limit).ok().flatten();
        let connecting = self.0.call(uri);

        Box::pin(async move {
            match limit {
                Some(limit) => {
                    tokio::time::timeout(limit, connecting).await.unwrap_or_else(|_| Err(NoConnection(limit).into()))
                }
                None => connecting.await,
            }
        })
    }
}

/// The proxy a connection goes to first.
struct Hop {
    uri: Uri,
    authorization: Option<String>,
}

/// TCP to the proxy, to the address the request names in place of the URL's host with no name looked up, or else to the
/// URL's host. TLS, which stands outside it, still checks the certificate against the URL's host.
#[derive(Clone)]
pub(crate) struct Routed {
    tcp: HttpConnector,
    proxy: Option<Arc<Hop>>,
}

impl Service<Uri> for Routed {
    type Response = Route;
    type Error = BoxError;
    type Future = Connecting<Route>;

    fn poll_ready(&mut self, context: &mut Context<'_>) -> Poll<Result<(), BoxError>> {
        self.tcp.poll_ready(context).map_err(Into::into)
    }

    fn call(&mut self, uri: Uri) -> Self::Future {
        let address = CONNECT.try_with(|connect| connect.address).ok().flatten();
        let to = match (&self.proxy, address) {
            (Some(proxy), _) => Ok(proxy.uri.clone()),
            (None, Some(address)) => at(&uri, address),
            (None, None) => Ok(uri.clone()),
        };
        let connecting = to.map(|to| self.tcp.call(to));
        let proxy = self.proxy.clone();

        Box::pin(async move {
            let mut stream = connecting?.await?;
            let Some(proxy) = proxy else {
                return Ok(Route { stream, proxied: false });
            };
            let tunnels = uri.scheme_str() == Some("https");
            if tunnels {
                tunnel(stream.inner_mut(), &uri, proxy.authorization.as_deref()).await?;
            }

            Ok(Route { stream, proxied: !tunnels })
        })
    }
}

/// The port of `uri`, or its scheme's.
fn port(uri: &Uri) -> u16 {
    uri.port_u16().unwrap_or(match uri.scheme_str() {
        Some("https") => 443,
        _ => 80,
    })
}

/// `uri` with `address` for its host.
fn at(uri: &Uri, address: IpAddr) -> Result<Uri, BoxError> {
    let authority = SocketAddr::new(address, port(uri)).to_string().parse()?;
    let mut parts = uri.clone().into_parts();
    parts.authority = Some(authority);

    Ok(Uri::from_parts(parts)?)
}

/// Has the proxy at the other end of `stream` connect it to the host of `uri`.
async fn tunnel(stream: &mut TcpStream, uri: &Uri, authorization: Option<&str>) -> Result<(), BoxError> {
    let to = format!("{}:{}", uri.host().unwrap_or_default(), port(uri));
    let mut request = format!("CONNECT {to} HTTP/1.1\r\nHost: {to}\r\n");
    if let Some(authorization) = authorization {
        request.push_str("Proxy-Authorization: ");
        request.push_str(authorization);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).await?;

    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        // The server behind the tunnel waits for the TLS hello, so nothing follows the proxy's head.
        if head.len() > TUNNEL_HEAD || stream.read_buf(&mut head).await? == 0 {
            return Err("the proxy gave no answer".into());
        }
    }
    let status = head.split(|byte| *byte == b' ').nth(1).unwrap_or_default();
    if head.starts_with(b"HTTP/1.") && status.starts_with(b"2") {
        return Ok(());
    }

    Err(format!("the proxy refused to connect to {to} with status {}", String::from_utf8_lossy(status)).into())
}

/// A connection, which says whether a proxy reads its requests and so needs each one's whole URL.
pub(crate) struct Route {
    stream: TokioIo<TcpStream>,
    proxied: bool,
}

impl Connection for Route {
    fn connected(&self) -> Connected {
        self.stream.connected().proxy(self.proxied)
    }
}

impl Read for Route {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: ReadBufCursor<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl Write for Route {
    fn poll_write(mut self: Pin<&mut Self>, context: &mut Context<'_>, bytes: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(context, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        slices: &[std::io::IoSlice<'_>],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write_vectored(context, slices)
    }
}

/// The connect limit ended the connection.
#[derive(Debug)]
pub(crate) struct NoConnection(Duration);

impl fmt::Display for NoConnection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "no connection within {} milliseconds", self.0.as_millis())
    }
}

impl Error for NoConnection {}
