//! The full-stack suite's app in Rust, as its users write it: axum, a sqlx pool, serde and askama templates.
//! benchmark/full-stack/sharp is the same app in PHP#, and benchmark/full-stack/go in Go.
//!
//! Usage: full-stack postgres|sqlite <database> <port> <connections>

use askama::Template;
use axum::Json;
use axum::Router;
use axum::extract::Path;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Html;
use axum::response::IntoResponse;
use axum::response::Response;
use axum::routing::get;
use axum::routing::post;
use hyper::server::conn::http1;
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use serde::Deserialize;
use serde::Serialize;
use sqlx::FromRow;

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Serialize)]
struct Message {
    message: &'static str,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct World {
    id: i32,
    random_number: i32,
}

#[derive(FromRow)]
struct Fortune {
    id: i32,
    message: String,
}

#[derive(Serialize, FromRow)]
struct Product {
    id: i32,
    name: String,
    description: String,
    cents: i32,
    stock: i32,
}

#[derive(FromRow)]
struct OrderLine {
    id: i32,
    customer: String,
    status: String,
    product: String,
    quantity: i32,
    cents: i32,
}

#[derive(Serialize)]
struct OrderView {
    id: i32,
    customer: String,
    status: String,
    lines: Vec<LineView>,
    total: i64,
}

#[derive(Serialize)]
struct LineView {
    product: String,
    quantity: i32,
    cents: i32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewOrder {
    customer_id: i32,
    lines: Vec<NewLine>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewLine {
    product_id: i32,
    quantity: i32,
}

#[derive(Serialize)]
struct Receipt {
    id: i32,
    total: i64,
}

#[derive(Template)]
#[template(path = "fortunes.html")]
struct Fortunes {
    fortunes: Vec<Fortune>,
}

#[derive(Template)]
#[template(path = "catalog.html")]
struct Catalog {
    title: &'static str,
    products: Vec<Product>,
}

struct Failure(StatusCode);

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        self.0.into_response()
    }
}

impl From<sqlx::Error> for Failure {
    fn from(error: sqlx::Error) -> Self {
        if matches!(error, sqlx::Error::RowNotFound) {
            return Self(StatusCode::NOT_FOUND);
        }
        eprintln!("error: {error}");

        Self(StatusCode::INTERNAL_SERVER_ERROR)
    }
}

impl From<askama::Error> for Failure {
    fn from(error: askama::Error) -> Self {
        eprintln!("error: {error}");

        Self(StatusCode::INTERNAL_SERVER_ERROR)
    }
}

async fn plaintext() -> &'static str {
    "Hello, World!"
}

async fn json() -> Json<Message> {
    Json(Message {
        message: "Hello, World!",
    })
}

fn random_id() -> i32 {
    fastrand::i32(1..=10_000)
}

/// The pages that read and write, once for each database, since sqlx types a pool by its database.
macro_rules! pages {
    ($name:ident, $database:ty, $begin:literal) => {
        mod $name {
            use super::*;

            type Pool = sqlx::Pool<$database>;

            async fn world(pool: &Pool, id: i32) -> Result<World, sqlx::Error> {
                sqlx::query_as("SELECT id, random_number FROM world WHERE id = $1").bind(id).fetch_one(pool).await
            }

            async fn db(State(pool): State<Pool>) -> Result<Json<World>, Failure> {
                Ok(Json(world(&pool, random_id()).await?))
            }

            async fn queries(State(pool): State<Pool>, Path(count): Path<usize>) -> Result<Json<Vec<World>>, Failure> {
                let mut worlds = Vec::with_capacity(count);
                for _ in 0..count {
                    worlds.push(world(&pool, random_id()).await?);
                }

                Ok(Json(worlds))
            }

            async fn product(State(pool): State<Pool>, Path(id): Path<i32>) -> Result<Json<Product>, Failure> {
                let product =
                    sqlx::query_as("SELECT id, name, description, cents, stock FROM products WHERE id = $1").bind(id);

                Ok(Json(product.fetch_one(&pool).await?))
            }

            async fn order(State(pool): State<Pool>, Path(id): Path<i32>) -> Result<Json<OrderView>, Failure> {
                let lines: Vec<OrderLine> = sqlx::query_as(
                    "SELECT o.id, c.name AS customer, o.status, p.name AS product, l.quantity, l.cents FROM orders o \
                     JOIN customers c ON c.id = o.customer_id JOIN order_lines l ON l.order_id = o.id \
                     JOIN products p ON p.id = l.product_id WHERE o.id = $1 ORDER BY l.id",
                )
                .bind(id)
                .fetch_all(&pool)
                .await?;
                let mut view: Option<OrderView> = None;
                for line in lines {
                    let view = view.get_or_insert_with(|| OrderView {
                        id: line.id,
                        customer: line.customer,
                        status: line.status,
                        lines: Vec::new(),
                        total: 0,
                    });
                    view.total += i64::from(line.quantity) * i64::from(line.cents);
                    view.lines.push(LineView { product: line.product, quantity: line.quantity, cents: line.cents });
                }

                view.map(Json).ok_or(Failure(StatusCode::NOT_FOUND))
            }

            async fn add(
                State(pool): State<Pool>,
                Json(new): Json<NewOrder>,
            ) -> Result<(StatusCode, Json<Receipt>), Failure> {
                let mut transaction = pool.begin_with($begin).await?;
                let (id,): (i32,) =
                    sqlx::query_as("INSERT INTO orders (customer_id, status) VALUES ($1, 'open') RETURNING id")
                        .bind(new.customer_id)
                        .fetch_one(&mut *transaction)
                        .await?;
                let mut total = 0;
                for line in &new.lines {
                    let (cents,): (i32,) = sqlx::query_as("SELECT cents FROM products WHERE id = $1")
                        .bind(line.product_id)
                        .fetch_one(&mut *transaction)
                        .await?;
                    sqlx::query(
                        "INSERT INTO order_lines (order_id, product_id, quantity, cents) VALUES ($1, $2, $3, $4)",
                    )
                    .bind(id)
                    .bind(line.product_id)
                    .bind(line.quantity)
                    .bind(cents)
                    .execute(&mut *transaction)
                    .await?;
                    total += i64::from(line.quantity) * i64::from(cents);
                }
                transaction.commit().await?;

                Ok((StatusCode::CREATED, Json(Receipt { id, total })))
            }

            async fn fortunes(State(pool): State<Pool>) -> Result<Html<String>, Failure> {
                let mut fortunes: Vec<Fortune> =
                    sqlx::query_as("SELECT id, message FROM fortune").fetch_all(&pool).await?;
                fortunes.push(Fortune { id: 0, message: "Additional fortune added at request time.".to_owned() });
                fortunes.sort_by(|a, b| a.message.cmp(&b.message));

                Ok(Html(Fortunes { fortunes }.render()?))
            }

            async fn catalog(State(pool): State<Pool>, Path(page): Path<i64>) -> Result<Html<String>, Failure> {
                let products = sqlx::query_as(
                    "SELECT id, name, description, cents, stock FROM products ORDER BY id LIMIT 50 OFFSET $1",
                )
                .bind((page - 1) * 50)
                .fetch_all(&pool)
                .await?;

                Ok(Html(Catalog { title: "Catalog", products }.render()?))
            }

            /// `writes` is where orders are added.
            pub fn router(pool: Pool, writes: Pool) -> Router {
                Router::new()
                    .route("/plaintext", get(plaintext))
                    .route("/json", get(json))
                    .route("/db", get(db))
                    .route("/queries/{count}", get(queries))
                    .route("/products/{id}", get(product))
                    .route("/orders/{id}", get(order))
                    .route("/orders", post(add).with_state(writes))
                    .route("/fortunes", get(fortunes))
                    .route("/catalog/{page}", get(catalog))
                    .with_state(pool)
            }
        }
    };
}

pages!(postgres, sqlx::Postgres, "BEGIN");
pages!(sqlite, sqlx::Sqlite, "BEGIN IMMEDIATE");

#[tokio::main]
async fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let [_, kind, database, port, connections] = &arguments[..] else {
        panic!("usage: full-stack postgres|sqlite <database> <port> <connections>");
    };
    let connections: u32 = connections.parse().expect("a number of connections");
    let router = if kind == "sqlite" {
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(database)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(connections)
            .min_connections(connections)
            .connect_with(options.clone());
        // SQLite lets one connection write at a time, so the writes wait in line for one, and not each for its lock.
        let writes = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options);

        sqlite::router(
            pool.await.expect("the database opens"),
            writes.await.expect("the database opens"),
        )
    } else {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(connections)
            .min_connections(connections)
            .test_before_acquire(false)
            .connect(database)
            .await
            .expect("the database opens");

        postgres::router(pool.clone(), pool)
    };
    let listener = tokio::net::TcpListener::bind(format!("127.0.0.1:{port}"))
        .await
        .expect("the port binds");
    // As `axum::serve` does, but for a socket that waits for no acknowledgement, and for one write of the answers to all
    // the requests that are there, as the Axum app of TechEmpower's benchmarks has it.
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            continue;
        };
        let _ = stream.set_nodelay(true);
        let service = TowerToHyperService::new(router.clone());
        tokio::spawn(async move {
            let _ = http1::Builder::new()
                .pipeline_flush(true)
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}
