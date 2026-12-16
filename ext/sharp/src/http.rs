//! Spec section 34: the HTTP driver of `Http`, on hyper, run by the I/O thread of `io`.
//!
//! The request and the answer each cross as one byte string. The request is its method, its URL, its time limit in
//! milliseconds (0 for none), each header as `name: value`, an empty line, and its body, each of the first lines ended
//! by a line break. The answer is its status, each header as `name: value`, an empty line, and its body.

use std::time::Duration;

use bytes::Bytes;
use http_body_util::BodyExt;
use http_body_util::Full;
use hyper_rustls::HttpsConnector;
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;

pub type HttpClient = Client<HttpsConnector<HttpConnector>, Full<Bytes>>;

/// The client of the I/O thread, which its runtime builds in.
pub fn client() -> Result<HttpClient, String> {
    let connector = HttpsConnectorBuilder::new()
        .with_native_roots()
        .map_err(|error| error.to_string())?
        .https_or_http()
        .enable_http1()
        .enable_http2()
        .build();

    Ok(Client::builder(TokioExecutor::new()).build(connector))
}

/// Performs the call `payload` describes and gives its answer.
pub async fn run(client: &HttpClient, payload: &[u8]) -> Result<Vec<u8>, String> {
    perform(client, parse(payload)?).await
}

struct Parsed {
    method: String,
    url: String,
    timeout: Option<Duration>,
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

async fn perform_call(client: &HttpClient, parsed: Parsed) -> Result<Vec<u8>, String> {
    let mut request = hyper::Request::builder()
        .method(parsed.method.as_str())
        .uri(parsed.url.as_str());
    for (name, value) in &parsed.headers {
        request = request.header(name.as_str(), value.as_str());
    }
    let request = request
        .body(Full::new(Bytes::from(parsed.body)))
        .map_err(|error| error.to_string())?;
    let call = async {
        let response = client
            .request(request)
            .await
            .map_err(|error| describe(&error))?;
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

    match parsed.timeout {
        Some(limit) => tokio::time::timeout(limit, call).await.unwrap_or_else(|_| {
            Err(format!(
                "Operation timed out after {} milliseconds",
                limit.as_millis()
            ))
        }),
        None => call.await,
    }
}

fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }

    text
}
