fn main() {
    let mut hits: i64 = 0;
    let mut length: i64 = 0;
    for i in 0..300_000 {
        let item = format!("item-{}", i);
        if item.contains("99") {
            hits += 1;
        }
        length += item.to_uppercase().replace("ITEM", "row").len() as i64;
    }
    println!("{} {}", hits, length);
}
