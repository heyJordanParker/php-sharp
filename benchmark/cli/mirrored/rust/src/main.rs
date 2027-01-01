fn main() {
    let words = ["stone", "river", "lantern", "no", "émigré", "windmill", "a"];
    let mut x = 57i64;
    let (mut length, mut same) = (0, 0);
    let mut last = String::new();
    for _ in 0..3000 {
        let mut line = Vec::new();
        for _ in 0..12 {
            x = x * 48271 % 2147483647;
            line.push(words[(x % 7) as usize]);
        }
        let text = line.join(" ");
        let turned =
            text.split(' ').rev().map(|word| word.chars().rev().collect::<String>()).collect::<Vec<_>>().join(" ");
        let back: String = turned.chars().rev().collect();
        same += i64::from(back == text);
        length += turned.chars().count();
        last = turned;
    }
    println!("{length} {same} {last}");
}
