fn main() {
    let parts: Vec<String> = (0..1_000_000).map(|i| format!("item-{i}")).collect();
    let text = parts.join(",");
    let upper = text.to_uppercase().replace("ITEM", "Product");
    let (mut length, mut sevens) = (0, 0);
    for part in upper.split(',') {
        length += part.chars().count();
        if part.ends_with('7') {
            sevens += 1;
        }
    }
    let mut built = String::new();
    for i in 0..300_000 {
        built += &format!("{i};");
    }
    println!(
        "{} {length} {sevens} {} {}",
        text.chars().count(),
        built.chars().count(),
        built.contains("299999;")
    );
}
