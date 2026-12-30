use std::cmp::Reverse;
use std::collections::BinaryHeap;

fn main() {
    let mut queue = BinaryHeap::new();
    let (mut x, mut sum) = (1i64, 0i64);
    for i in 0..300_000i64 {
        x = x * 48271 % 2147483647;
        queue.push(Reverse((x, i)));
        if i % 3 == 2 {
            sum += queue.pop().unwrap().0.1 % 1000;
        }
    }
    while let Some(Reverse((_, i))) = queue.pop() {
        sum = (sum * 31 + i) % 1_000_003;
    }
    println!("{sum}");
}
