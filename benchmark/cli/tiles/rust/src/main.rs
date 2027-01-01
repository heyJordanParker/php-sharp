use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::collections::HashMap;

const GOAL: &str = "123456780";

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Waiting {
    rank: Reverse<(usize, usize)>,
    tiles: String,
    empty: usize,
    steps: usize,
}

#[derive(Default)]
struct Puzzle {
    seen: usize,
}

impl Puzzle {
    fn distance(tiles: &str) -> usize {
        let mut distance = 0;
        for (place, tile) in tiles.chars().enumerate() {
            let wanted = GOAL.find(tile).unwrap_or(0);
            if wanted != 8 {
                distance += (place / 3).abs_diff(wanted / 3) + (place % 3).abs_diff(wanted % 3);
            }
        }
        distance
    }

    fn swapped(tiles: &str, one: usize, other: usize) -> String {
        let (first, last) = (one.min(other), one.max(other));
        [&tiles[..first], &tiles[last..=last], &tiles[first + 1..last], &tiles[first..=first], &tiles[last + 1..]]
            .concat()
    }

    fn solve(&mut self, start: &str) -> Option<usize> {
        let mut queue = BinaryHeap::new();
        let mut best: HashMap<String, usize> = HashMap::from([(start.to_owned(), 0)]);
        let mut made = 0;
        queue.push(Waiting {
            rank: Reverse((Self::distance(start), made)),
            tiles: start.to_owned(),
            empty: start.find('0').unwrap_or(0),
            steps: 0,
        });
        while let Some(position) = queue.pop() {
            if position.tiles == GOAL {
                return Some(position.steps);
            }
            if best[&position.tiles] < position.steps {
                continue;
            }
            self.seen += 1;
            for (down, right) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let row = position.empty as i64 / 3 + down;
                let column = position.empty as i64 % 3 + right;
                if !(0..3).contains(&row) || !(0..3).contains(&column) {
                    continue;
                }
                let place = (row * 3 + column) as usize;
                let tiles = Self::swapped(&position.tiles, position.empty, place);
                let steps = position.steps + 1;
                if steps < best.get(&tiles).copied().unwrap_or(1000) {
                    best.insert(tiles.clone(), steps);
                    made += 1;
                    let rank = Reverse((steps + Self::distance(&tiles), made));
                    queue.push(Waiting { rank, tiles, empty: place, steps });
                }
            }
        }
        None
    }
}

fn main() {
    for start in ["867254301", "123405786", "647850321", "536407182"] {
        let mut puzzle = Puzzle::default();
        let steps = puzzle.solve(start).map_or("never".to_owned(), |steps| format!("{steps} steps"));
        println!("{start}: {steps}, {} seen", puzzle.seen);
    }
}
