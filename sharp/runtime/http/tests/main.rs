//! The client against servers of this process, each of which answers as its test says.

mod bodies;
mod limits;
mod routes;
mod server;
mod steps;
mod tls;

use std::fmt::Debug;
use std::future::Future;
use std::sync::Arc;

use sharp_http::Call;
use sharp_http::HttpClient;

/// What a test can't go on without.
trait Must<T> {
    fn must(self, what: &str) -> T;
}

impl<T> Must<T> for Option<T> {
    fn must(self, what: &str) -> T {
        self.unwrap_or_else(|| panic!("no {what}"))
    }
}

impl<T, E: Debug> Must<T> for Result<T, E> {
    fn must(self, what: &str) -> T {
        self.unwrap_or_else(|error| panic!("{what}: {error:?}"))
    }
}

/// Why `given` failed, which it has to.
fn refusal<T>(given: Result<T, String>) -> String {
    given.err().must("failure")
}

/// Runs `test` on an event loop of its own, with a client of its own.
fn run<T>(test: impl AsyncFnOnce(Arc<HttpClient>) -> T) -> T {
    wait_for(async {
        let client = HttpClient::new().must("the client starts");

        test(Arc::new(client)).await
    })
}

fn wait_for<T>(work: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();

    runtime.must("the event loop starts").block_on(work)
}

fn get(url: String) -> Call {
    Call { method: "GET".to_owned(), url, ..Call::default() }
}

fn post(url: String, body: &'static [u8]) -> Call {
    Call { method: "POST".to_owned(), url, body: body.into(), ..Call::default() }
}
