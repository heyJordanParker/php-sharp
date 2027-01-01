use std::collections::HashMap;

struct Posting {
    page: usize,
    times: i64,
}

struct Found {
    page: usize,
    score: f64,
}

#[derive(Default)]
struct Finder {
    postings: HashMap<String, Vec<Posting>>,
    lengths: Vec<usize>,
}

fn words_of(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(' ')
        .map(|word| word.trim_matches(['.', ',', '!', '?']))
        .filter(|word| word.chars().count() > 2)
        .map(str::to_owned)
        .collect()
}

impl Finder {
    fn add(&mut self, text: &str) {
        let page = self.lengths.len();
        let words = words_of(text);
        self.lengths.push(words.len());
        let mut counts: HashMap<String, i64> = HashMap::new();
        for word in words {
            *counts.entry(word).or_default() += 1;
        }
        for (word, times) in counts {
            self.postings.entry(word).or_default().push(Posting { page, times });
        }
    }

    fn find(&self, query: &str, limit: usize) -> Vec<Found> {
        let mut scores: HashMap<usize, f64> = HashMap::new();
        for word in words_of(query) {
            let found = self.postings.get(&word).map(Vec::as_slice).unwrap_or_default();
            let weight = ((self.lengths.len() + 1) as f64 / (found.len() + 1) as f64).ln();
            for posting in found {
                let share = posting.times as f64 / self.lengths[posting.page] as f64;
                *scores.entry(posting.page).or_default() += share * weight;
            }
        }
        let mut found: Vec<Found> = scores.into_iter().map(|(page, score)| Found { page, score }).collect();
        found.sort_by(|one, other| other.score.total_cmp(&one.score).then(one.page.cmp(&other.page)));
        found.truncate(limit);
        found
    }
}

fn rounded(value: f64) -> f64 {
    (value * 10000.0).round() / 10000.0
}

fn main() {
    let words =
        ["Harbour", "lantern", "of", "window,", "river", "the", "Copper", "garden.", "a", "winter", "signal", "paper!"];
    let mut finder = Finder::default();
    let mut seed = 3usize;
    for _ in 0..4000 {
        let mut text = Vec::new();
        for _ in 0..60 {
            seed = seed * 16807 % 2147483647;
            let word = words[seed / 8 % 12];
            text.push(if seed % 5 == 0 { format!("{word}{}", seed / 128 % 300) } else { word.to_owned() });
        }
        finder.add(&text.join(" "));
    }
    println!("{} words", finder.postings.len());
    let mut sum = 0.0;
    for turn in 0..300 {
        let found = finder.find(&format!("river{turn} the lantern{}, copper", turn * 7 % 300), 10);
        sum += found.iter().map(|one| one.score).sum::<f64>();
        if turn % 100 == 0 {
            let shown: Vec<String> =
                found.iter().take(3).map(|one| format!("{} {}", one.page, rounded(one.score))).collect();
            println!("{}", shown.join(", "));
        }
    }
    println!("{}", rounded(sum));
}
