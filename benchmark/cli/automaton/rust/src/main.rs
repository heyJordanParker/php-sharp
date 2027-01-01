fn next(cells: &[bool], rule: i64) -> Vec<bool> {
    let count = cells.len();
    (0..count)
        .map(|at| {
            let left = if cells[(at + count - 1) % count] { 4 } else { 0 };
            let middle = if cells[at] { 2 } else { 0 };
            let right = if cells[(at + 1) % count] { 1 } else { 0 };
            (rule >> (left + middle + right)) % 2 == 1
        })
        .collect()
}

fn main() {
    let mut sum = 0;
    let mut shown = String::new();
    for rule in [30, 90, 110, 184] {
        let mut cells: Vec<bool> = (0..301).map(|at| at == 150 || at % 17 == 3).collect();
        for _ in 0..300 {
            cells = next(&cells, rule);
            sum += cells.iter().filter(|cell| **cell).count();
        }
        shown = cells.iter().map(|cell| if *cell { '#' } else { '.' }).collect();
    }
    println!("{sum} {shown}");
}
