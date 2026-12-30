fn main() {
    let mut held: Vec<i64> = Vec::new();
    let mut x = 13i64;
    for _ in 0..6000 {
        x = x * 48271 % 2147483647;
        let value = x % 100000;
        let place = held.partition_point(|&one| one < value);
        held.insert(place, value);
    }
    let mut sum = 0i64;
    for _ in 0..3000 {
        x = x * 48271 % 2147483647;
        let (mut low, mut high) = (0i64, held.len() as i64 - 1);
        while low <= high {
            let middle = (low + high) / 2;
            match held[middle as usize].cmp(&(x % 100000)) {
                std::cmp::Ordering::Equal => {
                    sum += held.remove(middle as usize);
                    break;
                }
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle - 1,
            }
        }
        sum += held.iter().position(|&one| one > x % 2000).unwrap_or(0) as i64;
    }
    held.retain(|value| value % 3 != 0);
    let every = held.iter().all(|value| value % 3 != 0);
    let some = held.contains(&77);
    println!("{} {sum} {every} {some} {}", held.len(), held.iter().rev().next().unwrap());
}
