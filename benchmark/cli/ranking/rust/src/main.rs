use std::collections::HashMap;

fn main() {
    let text = "the quick brown fox jumps over the lazy dog and the cat while a bird sings of the sun \
                over the hill and the river runs to the sea where a ship sails on";
    let words: Vec<&str> = text.split(' ').collect();
    let (mut x, mut sum) = (3i64, 0);
    let mut best = String::new();
    for _ in 0..120 {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for _ in 0..300 {
            x = x * 48271 % 2147483647;
            let word = words[x as usize % words.len()];
            *counts.entry(word).or_insert(0) += word.len() % 3 + 1;
        }
        let mut top: Vec<(&str, usize)> = counts.into_iter().collect();
        top.sort_by(|one, two| two.1.cmp(&one.1).then_with(|| one.0.cmp(two.0)));
        top.truncate(5);
        sum += top.iter().map(|pair| pair.1).sum::<usize>();
        best = top.iter().map(|(word, count)| format!("{word}={count}")).collect::<Vec<_>>().join(" ");
    }
    println!("{sum} {best}");
}
