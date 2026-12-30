use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Point {
    x: i64,
    y: i64,
}

fn main() {
    let start = [(1, 0), (2, 0), (0, 1), (1, 1), (1, 2)];
    let mut alive: HashSet<Point> = start.into_iter().map(|(x, y)| Point { x, y }).collect();
    for _ in 0..120 {
        let mut near: HashMap<Point, i64> = HashMap::new();
        for cell in &alive {
            for x in cell.x - 1..=cell.x + 1 {
                for y in cell.y - 1..=cell.y + 1 {
                    if x != cell.x || y != cell.y {
                        *near.entry(Point { x, y }).or_insert(0) += 1;
                    }
                }
            }
        }
        let next = near
            .iter()
            .filter(|&(point, &count)| count == 3 || count == 2 && alive.contains(point))
            .map(|(&point, _)| point)
            .collect();
        alive = next;
    }
    let sum: i64 = alive.iter().map(|cell| cell.x * 3 + cell.y).sum();
    println!("{} {sum}", alive.len());
}
