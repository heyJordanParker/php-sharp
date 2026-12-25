//! Spec section 34: the HTTP driver of `Http`, on hyper, run by the I/O thread of `io`.
//!
//! The request and the answer each cross as one byte string. The request is its method, its URL, its time limit in
//! milliseconds (0 for none), the address it connects to (empty for the URL's host), its connect limit in milliseconds
//! (empty for none), `follow` when it follows redirects and else an empty line, each header as `name: value`, an empty
//! line, and its body, each of the first lines ended by a line break. The answer is its status, each header as
//! `name: value`, an empty line, and its body.

use std::error::Error;
use std::fmt;
use std::future::Future;
use std::net::IpAddr;
use std::net::SocketAddr;
use std::pin::Pin;
use std::task::Context;
use std::task::Poll;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::BodyExt;
use http_body_util::Full;
use hyper::Response;
use hyper::Uri;
use hyper::body::Incoming;
use hyper_rustls::HttpsConnector;
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use tower_service::Service;
use url::Url;

/// The redirects one call follows at most, .NET's `MaxAutomaticRedirections`.
const MAXIMUM_REDIRECTS: usize = 50;

pub struct HttpClient {
    /// Keeps each connection for the next request to its scheme and host.
    kept: Client<Connector, Full<Bytes>>,
    /// Keeps none, for a request that names its address, so no checked address serves another request.
    fresh: Client<Connector, Full<Bytes>>,
}

/// The client of the I/O thread, which its runtime builds in.
pub fn client() -> Result<HttpClient, String> {
    let mut tcp = HttpConnector::new();
    tcp.enforce_http(false);
    let connector = Connector(
        HttpsConnectorBuilder::new()
            .with_native_roots()
            .map_err(|error| error.to_string())?
            .https_or_http()
            .enable_http1()
            .enable_http2()
            .wrap_connector(Addressed(tcp)),
    );

    Ok(HttpClient {
        kept: Client::builder(TokioExecutor::new()).build(connector.clone()),
        fresh: Client::builder(TokioExecutor::new())
            .pool_max_idle_per_host(0)
            .build(connector),
    })
}

/// How the request being sent connects, which the connector reads as hyper asks it for a connection.
#[derive(Clone, Copy)]
struct Connect {
    address: Option<IpAddr>,
    limit: Option<Duration>,
}

tokio::task_local! {
    static CONNECT: Connect;
}

type BoxError = Box<dyn Error + Send + Sync>;
type Connecting<T> = Pin<Box<dyn Future<Output = Result<T, BoxError>> + Send>>;

/// The connect limit, around TLS, around the address, around TCP.
#[derive(Clone)]
pub struct Connector(HttpsConnector<Addressed>);

impl Service<Uri> for Connector {
    type Response = <HttpsConnector<Addressed> as Service<Uri>>::Response;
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
                Some(limit) => tokio::time::timeout(limit, connecting)
                    .await
                    .unwrap_or_else(|_| Err(NoConnection(limit).into())),
                None => connecting.await,
            }
        })
    }
}

/// TCP to the address the request names in place of the URL's host, with no name looked up. TLS, which stands outside
/// it, still checks the certificate against the URL's host.
#[derive(Clone)]
pub struct Addressed(HttpConnector);

impl Service<Uri> for Addressed {
    type Response = <HttpConnector as Service<Uri>>::Response;
    type Error = BoxError;
    type Future = Connecting<Self::Response>;

    fn poll_ready(&mut self, context: &mut Context<'_>) -> Poll<Result<(), BoxError>> {
        self.0.poll_ready(context).map_err(Into::into)
    }

    fn call(&mut self, uri: Uri) -> Self::Future {
        let uri = match CONNECT.try_with(|connect| connect.address) {
            Ok(Some(address)) => at(uri, address),
            _ => Ok(uri),
        };
        match uri {
            Ok(uri) => {
                let connecting = self.0.call(uri);

                Box::pin(async move { connecting.await.map_err(Into::into) })
            }
            Err(error) => Box::pin(async move { Err(error) }),
        }
    }
}

/// `uri` with `address` for its host.
fn at(uri: Uri, address: IpAddr) -> Result<Uri, BoxError> {
    let port = uri.port_u16().unwrap_or(match uri.scheme_str() {
        Some("https") => 443,
        _ => 80,
    });
    let mut parts = uri.into_parts();
    parts.authority = Some(SocketAddr::new(address, port).to_string().parse()?);

    Ok(Uri::from_parts(parts)?)
}

#[derive(Debug)]
struct NoConnection(Duration);

impl fmt::Display for NoConnection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "no connection within {} milliseconds",
            self.0.as_millis()
        )
    }
}

impl Error for NoConnection {}

/// Performs the call `payload` describes and gives its answer.
pub async fn run(client: &HttpClient, payload: &[u8]) -> Result<Vec<u8>, String> {
    perform(client, parse(payload)?).await
}

struct Parsed {
    method: String,
    url: String,
    timeout: Option<Duration>,
    connect: Connect,
    follows: bool,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn parse(payload: &[u8]) -> Result<Parsed, String> {
    let mut rest = payload;
    let mut line = || -> Result<&[u8], String> {
        let end = rest
            .iter()
            .position(|byte| *byte == b'\n')
            .ok_or("the request is cut short")?;
        let (head, tail) = rest.split_at(end);
        rest = &tail[1..];

        Ok(head)
    };
    let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).map_err(|error| error.to_string());
    let method = text(line()?)?;
    let url = text(line()?)?;
    let milliseconds: u64 = text(line()?)?
        .parse()
        .map_err(|_| "the time limit is no number".to_owned())?;
    let address = text(line()?)?;
    let address = (!address.is_empty())
        .then(|| address.parse::<IpAddr>())
        .transpose()
        .map_err(|_| "the address to connect to is no IP address".to_owned())?;
    let limit = text(line()?)?;
    let limit = (!limit.is_empty())
        .then(|| limit.parse().map(Duration::from_millis))
        .transpose()
        .map_err(|_| "the connect limit is no number".to_owned())?;
    let follows = text(line()?)? == "follow";
    let mut headers = Vec::new();
    loop {
        let header = line()?;
        if header.is_empty() {
            break;
        }
        let header = text(header)?;
        let (name, value) = header.split_once(": ").ok_or("a header has no value")?;
        headers.push((name.to_owned(), value.to_owned()));
    }

    Ok(Parsed {
        method,
        url,
        timeout: (milliseconds > 0).then(|| Duration::from_millis(milliseconds)),
        connect: Connect { address, limit },
        follows,
        headers,
        body: rest.to_vec(),
    })
}

async fn perform(client: &HttpClient, parsed: Parsed) -> Result<Vec<u8>, String> {
    let url = parsed.url.clone();
    perform_call(client, parsed)
        .await
        .map_err(|error| format!("Http.send: {url} failed: {error}"))
}

async fn perform_call(client: &HttpClient, mut parsed: Parsed) -> Result<Vec<u8>, String> {
    let timeout = parsed.timeout;
    let call = async {
        let response = follow(client, &mut parsed).await?;
        let (head, body) = response.into_parts();
        let body = body
            .collect()
            .await
            .map_err(|error| describe(&error))?
            .to_bytes();
        let mut answer = format!("{}\n", head.status.as_u16()).into_bytes();
        for (name, value) in &head.headers {
            answer.extend_from_slice(name.as_str().as_bytes());
            answer.extend_from_slice(b": ");
            answer.extend_from_slice(value.as_bytes());
            answer.push(b'\n');
        }
        answer.push(b'\n');
        answer.extend_from_slice(&body);

        Ok(answer)
    };

    match timeout {
        Some(limit) => tokio::time::timeout(limit, call).await.unwrap_or_else(|_| {
            Err(format!(
                "Operation timed out after {} milliseconds",
                limit.as_millis()
            ))
        }),
        None => call.await,
    }
}

/// Sends the request and, where it follows redirects, each request a redirect asks for.
async fn follow(client: &HttpClient, parsed: &mut Parsed) -> Result<Response<Incoming>, String> {
    let mut followed = 0;
    loop {
        let response = send(client, parsed).await?;
        if !parsed.follows || followed == MAXIMUM_REDIRECTS {
            return Ok(response);
        }
        let Some(url) = redirected(&parsed.url, &response) else {
            return Ok(response);
        };
        redirect(parsed, response.status().as_u16(), url);
        followed += 1;
    }
}

async fn send(client: &HttpClient, parsed: &Parsed) -> Result<Response<Incoming>, String> {
    let mut request = hyper::Request::builder()
        .method(parsed.method.as_str())
        .uri(parsed.url.as_str());
    for (name, value) in &parsed.headers {
        request = request.header(name.as_str(), value.as_str());
    }
    let request = request
        .body(Full::new(Bytes::copy_from_slice(&parsed.body)))
        .map_err(|error| error.to_string())?;
    let client = match parsed.connect.address {
        Some(_) => &client.fresh,
        None => &client.kept,
    };

    CONNECT
        .scope(parsed.connect, client.request(request))
        .await
        .map_err(|error| describe(&error))
}

/// Where `response` to the request of `url` redirects, as .NET's `RedirectHandler` follows it: never from https to
/// http.
fn redirected(url: &str, response: &Response<Incoming>) -> Option<String> {
    if ![300, 301, 302, 303, 307, 308].contains(&response.status().as_u16()) {
        return None;
    }
    let location = response.headers().get(hyper::header::LOCATION)?;
    let from = Url::parse(url).ok()?;
    let to = from
        .join(std::str::from_utf8(location.as_bytes()).ok()?)
        .ok()?;
    let follows = match to.scheme() {
        "https" => true,
        "http" => from.scheme() == "http",
        _ => false,
    };

    follows.then(|| to.into())
}

/// Makes `parsed` the request a redirect of `status` asks for.
fn redirect(parsed: &mut Parsed, status: u16, url: String) {
    let becomes_get = match status {
        300..=302 => parsed.method == "POST",
        303 => parsed.method != "HEAD",
        _ => false,
    };
    if becomes_get {
        "GET".clone_into(&mut parsed.method);
        parsed.body.clear();
        parsed
            .headers
            .retain(|(name, _)| !name.to_ascii_lowercase().starts_with("content-"));
    }
    parsed
        .headers
        .retain(|(name, _)| !name.eq_ignore_ascii_case("authorization"));
    parsed.url = url;
}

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
