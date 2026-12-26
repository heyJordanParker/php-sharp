//! The plaintext test's server in Rust: each request answers `Hello, World!` as text/plain, on a tokio worker thread
//! for each CPU it may run on, as benchmark/runtime/app/Web.sharp answers it in PHP#. benchmark/web.sh measures it, and
//! benchmark/runtime/axum/count.sh counts the instructions a request of it retires on one CPU.

use axum::Router;
use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::get;

async fn plaintext() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/plain")], "Hello, World!")
}

#[tokio::main]
async fn main() {
    let listener = tokio::net::TcpListener::bind("0.0.0.0:8080").await.expect("port 8080 binds");
    axum::serve(listener, Router::new().route("/", get(plaintext))).await.expect("the server runs");
}
