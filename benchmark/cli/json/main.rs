use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Row {
    id: i64,
    value: i64,
}

fn main() {
    let rows: Vec<Row> = (0..50_000).map(|i| Row { id: i, value: (i * 13) % 1000 }).collect();
    let encoded = serde_json::to_string(&rows).unwrap();
    let decoded: Vec<Row> = serde_json::from_str(&encoded).unwrap();
    let total: i64 = decoded.iter().map(|row| row.value).sum();
    println!("{} {} {}", encoded.len(), decoded.len(), total);
}
