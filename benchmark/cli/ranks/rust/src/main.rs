use std::collections::HashMap;
use std::collections::HashSet;

#[derive(Clone)]
struct Score {
    player: String,
    points: i64,
    games: usize,
}

impl Score {
    fn after(&self, won: i64) -> Self {
        Self { player: self.player.clone(), points: self.points + won, games: self.games + 1 }
    }
}

#[derive(Default)]
struct Ranking {
    scores: HashMap<String, Score>,
    levels: HashMap<i64, HashSet<String>>,
}

impl Ranking {
    fn played(&mut self, player: &str, won: i64) {
        let new = Score { player: player.to_owned(), points: 0, games: 0 };
        let before = self.scores.get(player).cloned().unwrap_or(new);
        let after = before.after(won);
        if let Some(players) = self.levels.get_mut(&(before.points / 100)) {
            players.remove(player);
        }
        self.levels.entry(after.points / 100).or_default().insert(player.to_owned());
        self.scores.insert(player.to_owned(), after);
    }

    fn best(&self, count: usize) -> Vec<&Score> {
        let mut scores: Vec<&Score> = self.scores.values().collect();
        scores.sort_by(|one, other| other.points.cmp(&one.points).then_with(|| one.player.cmp(&other.player)));
        scores.truncate(count);
        scores
    }

    fn level(&self, player: &str) -> i64 {
        self.scores.get(player).map_or(0, |score| score.points) / 100
    }

    fn beside(&self, player: &str) -> i64 {
        self.levels.get(&self.level(player)).map_or(0, |players| players.len() as i64) - 1
    }
}

fn main() {
    let mut ranking = Ranking::default();
    let mut seed = 17i64;
    for _ in 0..60000 {
        seed = seed * 16807 % 2147483647;
        ranking.played(&format!("player {}", seed % 900), seed / 1024 % 25 - 6);
    }
    for score in ranking.best(6) {
        println!("{:<12}{:>6} in {} games", score.player, score.points, score.games);
    }
    let levels: Vec<String> = [1, 2, 3]
        .iter()
        .map(|number| {
            let player = format!("player {number}");
            format!("{}/{}", ranking.level(&player), ranking.beside(&player))
        })
        .collect();
    println!("{}", levels.join(" "));
}
