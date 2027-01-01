//! The one byte string a request of PHP# code crosses as, and its answer.
//!
//! A request is a step's name, a line break, and what the step reads:
//!
//! - `send` a call, in one step. The answer is the call's answer.
//! - `begin` a call, whose number the answer is.
//! - `write` a number, a line break and the next bytes of its body. `end` once the request takes no more.
//! - `answer` a number. The body ends, and the answer is the call's, without its body when the call `streams`.
//! - `read` a number. The next bytes of the answer's body, or nothing at its end.
//! - `close` a number, whose call ends where it stands.
//!
//! A call is the fields below, each as its name and its value, then an empty name, then the body. A name and a value are
//! each written `<length>:<bytes>`. `uploads` names a call whose body `write` gives, and `streams` one whose answer
//! `read` gives.
//!
//! An answer is `+` and what the step gives, or `-` and why it failed. A call's answer is its status, a line break, each
//! header as `name: value` and a line break, an empty line, and its body.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use hyper::HeaderMap;

use crate::Call;
use crate::HttpClient;
use crate::Proxy;

impl HttpClient {
    /// Runs the step `request` names and gives its answer.
    pub async fn run(self: &Arc<Self>, request: Bytes) -> Vec<u8> {
        self.step(&request).await.unwrap_or_else(|error| [b"-", error.as_bytes()].concat())
    }

    async fn step(self: &Arc<Self>, request: &Bytes) -> Result<Vec<u8>, String> {
        let (step, rest) = line(request)?;
        match step {
            b"send" => {
                let (call, _, _) = call(request, rest)?;
                let answered = self.send(call).await?;

                Ok(answer(answered.status, &answered.headers, &answered.body))
            }
            b"begin" => {
                let (call, uploads, streams) = call(request, rest)?;

                Ok(given(self.begin(call, uploads, streams).to_string().as_bytes()))
            }
            b"write" => {
                let (number, bytes) = line(rest)?;
                let taken = self.write(number_of(number)?, request.slice_ref(bytes)).await;

                Ok(given(if taken { b"" } else { b"end" }))
            }
            b"answer" => self.answer(number_of(rest)?).await,
            b"read" => Ok(given(&self.read(number_of(rest)?).await?)),
            b"close" => {
                self.close(number_of(rest)?);

                Ok(given(b""))
            }
            _ => Err(format!("the HTTP client has no step {}", String::from_utf8_lossy(step))),
        }
    }
}

/// The answer of a step that gives `bytes`.
fn given(bytes: &[u8]) -> Vec<u8> {
    [b"+", bytes].concat()
}

fn short() -> String {
    "the request is cut short".to_owned()
}

fn line(bytes: &[u8]) -> Result<(&[u8], &[u8]), String> {
    let end = bytes.iter().position(|byte| *byte == b'\n').ok_or_else(short)?;

    Ok((&bytes[..end], &bytes[end + 1..]))
}

fn number_of(bytes: &[u8]) -> Result<u64, String> {
    std::str::from_utf8(bytes).ok().and_then(|text| text.trim_end().parse().ok()).ok_or_else(short)
}

/// The field at the front of `rest`, which it takes off.
fn field<'request>(rest: &mut &'request [u8]) -> Result<&'request [u8], String> {
    let colon = rest.iter().position(|byte| *byte == b':').ok_or_else(short)?;
    let length = usize::try_from(number_of(&rest[..colon])?).map_err(|_| short())?;
    let end = (colon + 1).checked_add(length).ok_or_else(short)?;
    let value = rest.get(colon + 1..end).ok_or_else(short)?;
    *rest = &rest[end..];

    Ok(value)
}

/// The call `rest` of `request` holds, whether its body is written in parts, and whether its answer is read in parts.
fn call(request: &Bytes, mut rest: &[u8]) -> Result<(Call, bool, bool), String> {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let mut call = Call::default();
    let (mut uploads, mut streams) = (false, false);
    loop {
        let name = field(&mut rest)?;
        if name.is_empty() {
            break;
        }
        let value = field(&mut rest)?;
        let milliseconds = || number_of(value).map(|limit| Some(Duration::from_millis(limit)));
        match name {
            b"method" => call.method = text(value),
            b"url" => call.url = text(value),
            b"timeout" => call.timeout = milliseconds()?,
            b"read" => call.read_timeout = milliseconds()?,
            b"connect" => call.connect_timeout = milliseconds()?,
            b"address" => {
                let address = text(value).parse().map_err(|_| "the address to connect to is no IP address")?;
                call.address = Some(address);
            }
            b"redirects" => call.redirects = usize::try_from(number_of(value)?).unwrap_or(usize::MAX),
            b"proxy" => call.proxy = Some(Proxy { url: text(value), authorization: None }),
            b"proxy-authorization" => {
                if let Some(proxy) = &mut call.proxy {
                    proxy.authorization = Some(text(value));
                }
            }
            b"roots" => call.tls.roots = value.to_vec(),
            b"certificate" => call.tls.certificate = value.to_vec(),
            b"key" => call.tls.key = value.to_vec(),
            b"uploads" => uploads = true,
            b"streams" => streams = true,
            b"header" => {
                let value = text(value);
                let (name, value) = value.split_once(": ").ok_or("a header has no value")?;
                call.headers.push((name.to_owned(), value.to_owned()));
            }
            _ => return Err(format!("the HTTP client has no setting {}", text(name))),
        }
    }
    call.body = request.slice_ref(rest);

    Ok((call, uploads, streams))
}

/// The answer of a step that gives a call's answer.
pub(crate) fn answer(status: u16, headers: &HeaderMap, body: &[u8]) -> Vec<u8> {
    let length: usize = headers.iter().map(|(name, value)| name.as_str().len() + value.len() + 3).sum();
    let mut answer = Vec::with_capacity(length + body.len() + 8);
    answer.push(b'+');
    answer.extend_from_slice(status.to_string().as_bytes());
    answer.push(b'\n');
    for (name, value) in headers {
        answer.extend_from_slice(name.as_str().as_bytes());
        answer.extend_from_slice(b": ");
        answer.extend_from_slice(value.as_bytes());
        answer.push(b'\n');
    }
    answer.push(b'\n');
    answer.extend_from_slice(body);

    answer
}
