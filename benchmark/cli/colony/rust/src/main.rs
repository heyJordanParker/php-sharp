use std::collections::HashMap;
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Cell {
    row: i64,
    column: i64,
}

impl Cell {
    fn neighbours(&self) -> Vec<Cell> {
        let mut cells = Vec::new();
        for row in self.row - 1..=self.row + 1 {
            for column in self.column - 1..=self.column + 1 {
                if row != self.row || column != self.column {
                    cells.push(Cell { row, column });
                }
            }
        }
        cells
    }
}

fn next(alive: &HashSet<Cell>) -> HashSet<Cell> {
    let mut counts: HashMap<Cell, i64> = HashMap::new();
    for cell in alive {
        for near in cell.neighbours() {
            *counts.entry(near).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .filter(|(cell, count)| *count == 3 || *count == 2 && alive.contains(cell))
        .map(|(cell, _)| cell)
        .collect()
}

fn main() {
    let mut alive = HashSet::new();
    let mut seed = 91i64;
    for _ in 0..1200 {
        seed = seed * 16807 % 2147483647;
        alive.insert(Cell { row: seed % 60, column: seed / 64 % 60 });
    }
    for turn in 1..=100 {
        alive = next(&alive);
        if turn % 20 == 0 {
            let farthest = alive.iter().map(|cell| cell.row.abs() + cell.column.abs()).max().unwrap();
            println!("{turn}: {} alive, {farthest} away", alive.len());
        }
    }
}
