fn main() {
    let mut ring: Vec<i64> = (1..=3000).collect();
    let mut at = 0;
    let mut sum = 0;
    while ring.len() > 1 {
        at = (at + 6) % ring.len();
        sum = (sum * 31 + ring.remove(at)) % 1000003;
    }
    let mut moved: Vec<i64> = Vec::new();
    for i in 0..2000usize {
        moved.insert(i * 7 % (moved.len() + 1), i as i64);
    }
    let unique = moved[..500].iter().filter(|one| !moved[1500..2000].contains(&(**one + 1))).count();
    println!("{} {sum} {} {unique}", ring[0], moved[1000]);
}
