//! The plaintext test's server in Rust: each request answers `Hello, World!` as text/plain, on one tokio worker thread,
//! as benchmark/runtime/Plaintext.sharp answers it in PHP#. benchmark/runtime/axum/count.sh counts the instructions a
//! request of it retires.

use axum::Router;
use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::get;

async fn plaintext() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/plain")], "Hello, World!")
}

#[tokio::main(flavor = "multi_thread", worker_threads = 1)]
async fn main() {
    let listener = tokio::net::TcpListener::bind("0.0.0.0:8080").await.expect("port 8080 binds");
    axum::serve(listener, Router::new().route("/", get(plaintext))).await.expect("the server runs");
}
