use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::collections::HashMap;

fn main() {
    let mut sum = 0;
    for goal in 1..=30i64 {
        let (first, second) = (17 + goal % 5, 31);
        let mut queue = BinaryHeap::new();
        let mut steps: HashMap<i64, i64> = HashMap::from([(0, 0)]);
        queue.push(Reverse((0, 0)));
        let mut found = -1;
        while let Some(Reverse((_, state))) = queue.pop() {
            let (one, two) = (state / 100, state % 100);
            let taken = steps[&state];
            if one == goal || two == goal {
                found = taken;
                break;
            }
            let into = one.min(second - two);
            let back = two.min(first - one);
            for next in [
                first * 100 + two,
                one * 100 + second,
                two,
                one * 100,
                (one - into) * 100 + two + into,
                (one + back) * 100 + two - back,
            ] {
                if !steps.contains_key(&next) {
                    steps.insert(next, taken + 1);
                    queue.push(Reverse((taken + 1, next)));
                }
            }
        }
        sum = (sum * 31 + found + 1) % 1000003;
    }
    println!("{sum}");
}
