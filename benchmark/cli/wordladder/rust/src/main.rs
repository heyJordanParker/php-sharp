use std::collections::HashMap;
use std::collections::HashSet;

fn main() {
    let letters = ['a', 'b', 'c', 'd'];
    let mut words: HashSet<String> = HashSet::new();
    let mut order: Vec<String> = Vec::new();
    for a in letters {
        for b in letters {
            for c in letters {
                for d in letters {
                    if a != d || b == c {
                        let word: String = [a, b, c, d].iter().collect();
                        words.insert(word.clone());
                        order.push(word);
                    }
                }
            }
        }
    }
    let mut sum = 0;
    for start in &order[..12] {
        let mut steps: HashMap<String, i64> = HashMap::from([(start.clone(), 0)]);
        let mut queue = vec![start.clone()];
        let mut at = 0;
        while at < queue.len() {
            let word = queue[at].clone();
            at += 1;
            let taken = steps[&word] + 1;
            for i in 0..4 {
                for letter in letters {
                    let next = format!("{}{letter}{}", &word[..i], &word[i + 1..]);
                    if words.contains(&next) && !steps.contains_key(&next) {
                        steps.insert(next.clone(), taken);
                        queue.push(next);
                    }
                }
            }
        }
        sum = (sum * 31 + steps.len() as i64 * 10 + steps[&queue[queue.len() - 1]]) % 1000003;
    }
    println!("{sum} {}", words.len());
}
