use std::collections::HashMap;

fn collatz(steps: &mut HashMap<i64, i64>, number: i64) -> i64 {
    if number == 1 {
        return 0;
    }
    if let Some(known) = steps.get(&number) {
        return *known;
    }
    let count = 1 + collatz(steps, if number % 2 == 0 { number / 2 } else { 3 * number + 1 });
    steps.insert(number, count);
    count
}

struct Knapsack {
    weights: Vec<i64>,
    values: Vec<i64>,
    known: HashMap<(usize, i64), i64>,
}

impl Knapsack {
    fn best(&mut self, item: usize, room: i64) -> i64 {
        if item == self.weights.len() {
            return 0;
        }
        if let Some(found) = self.known.get(&(item, room)) {
            return *found;
        }
        let mut best = self.best(item + 1, room);
        let weight = self.weights[item];
        if weight <= room {
            best = best.max(self.values[item] + self.best(item + 1, room - weight));
        }
        self.known.insert((item, room), best);
        best
    }
}

fn main() {
    let mut steps = HashMap::new();
    let mut longest = 1;
    for number in 1..60000 {
        if collatz(&mut steps, number) > collatz(&mut steps, longest) {
            longest = number;
        }
    }
    println!("{longest} takes {}, {} known", collatz(&mut steps, longest), steps.len());
    let (mut weights, mut values) = (Vec::new(), Vec::new());
    let mut seed = 7;
    for _ in 0..60 {
        seed = seed * 16807 % 2147483647i64;
        weights.push(seed % 40 + 5);
        values.push(seed / 64 % 90 + 1);
    }
    let sum: i64 = values.iter().sum();
    let mut knapsack = Knapsack { weights, values, known: HashMap::new() };
    println!("{} of {sum}, {} states", knapsack.best(0, 1000), knapsack.known.len());
}
