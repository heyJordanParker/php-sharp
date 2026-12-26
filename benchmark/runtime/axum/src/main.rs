//! The plaintext test's server in Rust: each request answers `Hello, World!` as text/plain, on a tokio worker thread
//! for each CPU it may run on, as benchmark/runtime/app/Web.sharp answers it in PHP#. benchmark/web.sh measures it, and
//! benchmark/runtime/axum/count.sh counts the instructions a request of it retires on one CPU.

use std::sync::atomic::{AtomicU64, Ordering};

use axum::Router;
use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::get;
use rusqlite::{Connection, OpenFlags};

async fn plaintext() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/plain")], "Hello, World!")
}

static READS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static DATABASE: Connection = Connection::open_with_flags("/database.sqlite", OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("/database.sqlite opens");
}

async fn database() -> impl IntoResponse {
    let id = READS.fetch_add(7919, Ordering::Relaxed) % 10_000 + 1;
    let body = DATABASE.with(|database| {
        let mut read = database
            .prepare_cached("select id, randomNumber from world where id = ?1")
            .expect("world reads");
        read.query_row([id as i64], |row| {
            Ok(format!(
                "{{\"id\":{},\"randomNumber\":{}}}",
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?
            ))
        })
        .expect("world holds the row")
    });
    ([(header::CONTENT_TYPE, "application/json")], body)
}

#[tokio::main]
async fn main() {
    let listener = tokio::net::TcpListener::bind("0.0.0.0:8080")
        .await
        .expect("port 8080 binds");
    axum::serve(
        listener,
        Router::new()
            .route("/", get(plaintext))
            .route("/db", get(database)),
    )
    .await
    .expect("the server runs");
}
