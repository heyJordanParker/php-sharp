//! The full-stack suite's Rust server: axum, SQLx, serde and askama, on PostgreSQL or SQLite.
//!
//! `DATABASE_URL` names the database, `LISTEN` the address and `POOL` the most connections.

use askama::Template;
use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use serde::{Deserialize, Serialize};

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Serialize)]
struct Message {
    message: &'static str,
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct World {
    id: i32,
    random_number: i32,
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct Product {
    id: i32,
    name: String,
    description: String,
    price_cents: i32,
    stock: i32,
}

#[derive(sqlx::FromRow)]
struct OrderRow {
    id: i32,
    customer: String,
    email: String,
    total_cents: i32,
    status: String,
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct LineRow {
    product: String,
    quantity: i32,
    price_cents: i32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OrderView {
    id: i32,
    customer: String,
    email: String,
    total_cents: i32,
    status: String,
    lines: Vec<LineRow>,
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
#[serde(rename_all = "camelCase")]
struct Created {
    id: i32,
    total_cents: i32,
}

#[derive(Deserialize)]
struct Queries {
    queries: usize,
}

#[derive(Deserialize)]
struct Page {
    after: i32,
}

#[derive(Template)]
#[template(path = "catalog.html")]
struct Catalog {
    title: &'static str,
    products: Vec<Product>,
}

struct Failure(sqlx::Error);

impl From<sqlx::Error> for Failure {
    fn from(error: sqlx::Error) -> Self {
        Self(error)
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        match self.0 {
            sqlx::Error::RowNotFound => StatusCode::NOT_FOUND.into_response(),
            error => {
                eprintln!("error: {error}");
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        }
    }
}

/// A random id from 1 to 10,000, from a generator of each thread.
fn random_id() -> i32 {
    use std::cell::Cell;
    thread_local!(static STATE: Cell<u64> = const { Cell::new(0) });
    STATE.with(|state| {
        let mut x = state.get();
        if x == 0 {
            x = std::ptr::from_ref(state) as u64 | 1;
        }
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        state.set(x);
        (x % 10_000) as i32 + 1
    })
}

async fn json() -> Json<Message> {
    Json(Message { message: "Hello, World!" })
}

/// The handlers on one of SQLx's databases, whose SQL is the same.
macro_rules! handlers {
    ($name:ident, $pool:ty, $write:ident) => {
        mod $name {
            use super::*;

            type Pool = State<$pool>;

            async fn product(State(pool): Pool, Path(id): Path<i32>) -> Result<Json<Product>, Failure> {
                let sql = "SELECT id, name, description, price_cents, stock FROM products WHERE id = $1";

                Ok(Json(sqlx::query_as(sql).bind(id).fetch_one(&pool).await?))
            }

            async fn queries(State(pool): Pool, Query(asked): Query<Queries>) -> Result<Json<Vec<World>>, Failure> {
                let mut worlds = Vec::with_capacity(asked.queries);
                let mut connection = pool.acquire().await?;
                for _ in 0..asked.queries {
                    let sql = "SELECT id, random_number FROM world WHERE id = $1";
                    worlds.push(sqlx::query_as(sql).bind(random_id()).fetch_one(&mut *connection).await?);
                }

                Ok(Json(worlds))
            }

            async fn updates(State(pool): Pool, Query(asked): Query<Queries>) -> Result<Json<Vec<World>>, Failure> {
                // Each request writes its rows in one order, so two never wait for each other.
                let mut ids: Vec<i32> = (0..asked.queries).map(|_| random_id()).collect();
                ids.sort_unstable();
                let mut worlds: Vec<World> = Vec::with_capacity(ids.len());
                let mut connection = pool.acquire().await?;
                for id in ids {
                    let sql = "SELECT id, random_number FROM world WHERE id = $1";
                    let mut world: World = sqlx::query_as(sql).bind(id).fetch_one(&mut *connection).await?;
                    world.random_number = random_id();
                    worlds.push(world);
                }
                super::$write(&mut connection, &worlds).await?;

                Ok(Json(worlds))
            }

            async fn order(State(pool): Pool, Path(id): Path<i32>) -> Result<Json<OrderView>, Failure> {
                let mut connection = pool.acquire().await?;
                let sql = "SELECT o.id, c.name AS customer, c.email, o.total_cents, o.status FROM orders o JOIN customers c ON c.id = o.customer_id WHERE o.id = $1";
                let order: OrderRow = sqlx::query_as(sql).bind(id).fetch_one(&mut *connection).await?;
                let sql = "SELECT p.name AS product, l.quantity, l.price_cents FROM order_lines l JOIN products p ON p.id = l.product_id WHERE l.order_id = $1 ORDER BY l.id";
                let lines = sqlx::query_as(sql).bind(id).fetch_all(&mut *connection).await?;

                Ok(Json(OrderView {
                    id: order.id,
                    customer: order.customer,
                    email: order.email,
                    total_cents: order.total_cents,
                    status: order.status,
                    lines,
                }))
            }

            async fn buy(
                State(pool): Pool,
                Json(mut asked): Json<NewOrder>,
            ) -> Result<(StatusCode, Json<Created>), Failure> {
                // Each order takes its products in one order, so two never wait for each other.
                asked.lines.sort_by_key(|line| line.product_id);
                let mut transaction = pool.begin().await?;
                let mut prices = Vec::with_capacity(asked.lines.len());
                let mut total_cents = 0;
                for line in &asked.lines {
                    let sql = "UPDATE products SET stock = stock - $1 WHERE id = $2 RETURNING price_cents";
                    let price: i32 = sqlx::query_scalar(sql)
                        .bind(line.quantity)
                        .bind(line.product_id)
                        .fetch_one(&mut *transaction)
                        .await?;
                    prices.push(price);
                    total_cents += price * line.quantity;
                }
                let sql = "INSERT INTO orders (customer_id, total_cents, status) VALUES ($1, $2, $3) RETURNING id";
                let id: i32 = sqlx::query_scalar(sql)
                    .bind(asked.customer_id)
                    .bind(total_cents)
                    .bind("new")
                    .fetch_one(&mut *transaction)
                    .await?;
                for (line, price) in asked.lines.iter().zip(prices) {
                    let sql = "INSERT INTO order_lines (order_id, product_id, quantity, price_cents) VALUES ($1, $2, $3, $4)";
                    sqlx::query(sql)
                        .bind(id)
                        .bind(line.product_id)
                        .bind(line.quantity)
                        .bind(price)
                        .execute(&mut *transaction)
                        .await?;
                }
                transaction.commit().await?;

                Ok((StatusCode::CREATED, Json(Created { id, total_cents })))
            }

            async fn catalog(State(pool): Pool, Query(page): Query<Page>) -> Result<Html<String>, Failure> {
                let sql = "SELECT id, name, description, price_cents, stock FROM products WHERE id > $1 ORDER BY id LIMIT 50";
                let products = sqlx::query_as(sql).bind(page.after).fetch_all(&pool).await?;
                let page = Catalog { title: "Catalog", products };

                Ok(Html(page.render().expect("the catalog renders")))
            }

            pub fn routes(pool: $pool) -> Router {
                Router::new()
                    .route("/json", get(json))
                    .route("/products/{id}", get(product))
                    .route("/queries", get(queries))
                    .route("/updates", post(updates))
                    .route("/orders/{id}", get(order))
                    .route("/orders", post(buy))
                    .route("/catalog", get(catalog))
                    .with_state(pool)
            }
        }
    };
}

/// Writes every row with one statement.
async fn write_postgres(connection: &mut sqlx::PgConnection, worlds: &[World]) -> Result<(), sqlx::Error> {
    let sql = "UPDATE world SET random_number = new.number FROM unnest($1::int[], $2::int[]) AS new (id, number) WHERE world.id = new.id";
    let ids: Vec<i32> = worlds.iter().map(|world| world.id).collect();
    let numbers: Vec<i32> = worlds.iter().map(|world| world.random_number).collect();
    sqlx::query(sql).bind(ids).bind(numbers).execute(connection).await?;

    Ok(())
}

async fn write_sqlite(connection: &mut sqlx::SqliteConnection, worlds: &[World]) -> Result<(), sqlx::Error> {
    use sqlx::Connection;
    let mut transaction = connection.begin().await?;
    for world in worlds {
        let sql = "UPDATE world SET random_number = $1 WHERE id = $2";
        sqlx::query(sql).bind(world.random_number).bind(world.id).execute(&mut *transaction).await?;
    }

    transaction.commit().await
}

handlers!(postgres, sqlx::PgPool, write_postgres);
handlers!(sqlite, sqlx::SqlitePool, write_sqlite);

#[tokio::main]
async fn main() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL names the database");
    let listen = std::env::var("LISTEN").unwrap_or_else(|_| "127.0.0.1:8081".to_owned());
    let size = std::env::var("POOL").ok().and_then(|size| size.parse().ok()).unwrap_or(32);
    let routes = if url.starts_with("postgres") {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(size)
            .min_connections(size)
            .test_before_acquire(false)
            .connect(&url)
            .await
            .expect("PostgreSQL answers");
        postgres::routes(pool)
    } else {
        use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous};
        let options = url
            .parse::<SqliteConnectOptions>()
            .expect("DATABASE_URL names a file")
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(std::time::Duration::from_secs(10));
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(size)
            .min_connections(size)
            .test_before_acquire(false)
            .connect_with(options)
            .await
            .expect("the SQLite file opens");
        sqlite::routes(pool)
    };
    let listener = tokio::net::TcpListener::bind(&listen).await.expect("the address binds");
    println!("Now listening on: http://{listen}");
    axum::serve(listener, routes).await.expect("the server runs");
}
