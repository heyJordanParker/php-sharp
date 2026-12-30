use std::collections::HashMap;

fn length_of(number: i64, known: &mut HashMap<i64, i64>) -> i64 {
    if let Some(length) = known.get(&number) {
        return *length;
    }
    let next = if number % 2 == 0 { number / 2 } else { number * 3 + 1 };
    let found = length_of(next, known) + 1;
    known.insert(number, found);
    found
}

fn main() {
    let mut known = HashMap::from([(1, 1)]);
    let (mut longest, mut start) = (0, 0);
    for i in 1..200_000 {
        let length = length_of(i, &mut known);
        if length > longest {
            longest = length;
            start = i;
        }
    }
    println!("{start} {longest} {}", known.len());
}
