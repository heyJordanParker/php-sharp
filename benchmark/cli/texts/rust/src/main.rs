fn main() {
    let mut sum = 0;
    for i in 0..60000 {
        let path = format!("/shop/items/{i}/photos/{}.jpg?size={}", i % 9, if i % 3 == 0 { "large" } else { "small" });
        let question = path.find('?').unwrap_or(path.len());
        let plain = &path[..question];
        let dot = plain.rfind('.').unwrap_or(0);
        let kind = &plain[dot + 1..];
        sum += kind.chars().count();
        sum += if path.contains("large") { 2 } else { 0 };
        sum += plain.strip_prefix("/shop/").unwrap_or(plain).replace('/', "-").chars().count();
        sum += usize::from(plain.to_uppercase().starts_with("/SHOP"));
        sum += format!("{:0>8}", i.to_string()).chars().count();
    }
    println!("{sum}");
}
