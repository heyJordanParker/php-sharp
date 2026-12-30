use std::fmt::Write;

use axum::Json;
use axum::Router;
use axum::extract::Path;
use axum::routing::get;
use serde::Serialize;

#[derive(Serialize)]
struct Order {
    id: i64,
    customer: String,
    total: f64,
    paid: bool,
    items: Vec<String>,
}

fn order(id: i64) -> Order {
    Order {
        id,
        customer: format!("Customer {id}"),
        total: id as f64 * 1.25,
        paid: id % 2 == 0,
        items: vec!["lamp".to_owned(), format!("chair {id}")],
    }
}

fn orders(count: i64) -> Vec<Order> {
    (1..=count).map(order).collect()
}

async fn page() -> String {
    let mut rows = String::new();
    for order in orders(100) {
        let _ = writeln!(rows, "<tr><td>{}</td><td>{}</td><td>{}</td></tr>", order.id, order.customer, order.total);
    }
    format!("<table>\n{rows}</table>\n")
}

#[tokio::main]
async fn main() {
    let app = Router::new()
        .route("/", get(|| async { "Hello from the shop." }))
        .route("/orders", get(|| async { Json(orders(100)) }))
        .route("/orders/{id}", get(|Path(id): Path<i64>| async move { Json(order(id)) }))
        .route("/page", get(page));
    let address = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:0".to_owned());
    let listener = tokio::net::TcpListener::bind(address).await.unwrap();
    println!("Listening on http://{}", listener.local_addr().unwrap());
    axum::serve(listener, app).await.unwrap();
}
