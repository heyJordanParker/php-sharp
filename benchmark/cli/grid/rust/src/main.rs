use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Cell {
    x: i64,
    y: i64,
}

fn around(cell: Cell) -> Vec<Cell> {
    vec![
        Cell { x: cell.x + 1, y: cell.y },
        Cell { x: cell.x - 1, y: cell.y },
        Cell { x: cell.x, y: cell.y + 1 },
        Cell { x: cell.x, y: cell.y - 1 },
    ]
}

fn open(cell: Cell) -> bool {
    cell.x >= 0 && cell.y >= 0 && cell.x < 500 && cell.y < 500 && cell.x * cell.y % 5 != 3
}

fn main() {
    let mut seen: HashSet<Cell> = HashSet::from([Cell { x: 0, y: 0 }]);
    let mut edge = vec![Cell { x: 0, y: 0 }];
    let mut steps = 0;
    while !edge.is_empty() {
        let mut next = Vec::new();
        for cell in &edge {
            for near in around(*cell) {
                if open(near) && !seen.contains(&near) {
                    seen.insert(near);
                    next.push(near);
                }
            }
        }
        edge = next;
        steps += 1;
    }
    println!("{} {}", seen.len(), steps);
}
