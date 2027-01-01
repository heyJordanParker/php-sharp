//! The request a redirect asks for, as .NET's `RedirectHandler` makes it.

use bytes::Bytes;
use hyper::Response;
use hyper::body::Incoming;
use hyper::header::LOCATION;
use url::Url;

use crate::Call;

pub(crate) struct Next {
    url: String,
    becomes_get: bool,
    /// The next request sends this one's body again.
    pub(crate) keeps_body: bool,
}

/// Where `response` redirects `call`: never from https to http.
pub(crate) fn next(call: &Call, response: &Response<Incoming>) -> Option<Next> {
    let status = response.status().as_u16();
    let becomes_get = match status {
        300..=302 => call.method == "POST",
        303 => call.method != "HEAD",
        307 | 308 => false,
        _ => return None,
    };
    let location = response.headers().get(LOCATION)?;
    let from = Url::parse(&call.url).ok()?;
    let to = from.join(std::str::from_utf8(location.as_bytes()).ok()?).ok()?;
    let follows = match to.scheme() {
        "https" => true,
        "http" => from.scheme() == "http",
        _ => false,
    };

    follows.then(|| Next { url: to.into(), becomes_get, keeps_body: !becomes_get })
}

impl Next {
    /// Makes `call` the request the redirect asks for. `Authorization` is for the first server alone.
    pub(crate) fn apply(self, call: &mut Call) {
        if self.becomes_get {
            "GET".clone_into(&mut call.method);
            call.body = Bytes::new();
            call.headers.retain(|(name, _)| !name.to_ascii_lowercase().starts_with("content-"));
        }
        call.headers.retain(|(name, _)| !name.eq_ignore_ascii_case("authorization"));
        call.url = self.url;
    }
}
