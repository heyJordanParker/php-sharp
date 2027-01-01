fn main() {
    let size = 512usize;
    let mut cells: Vec<Vec<bool>> = Vec::new();
    let mut seed: i64 = 3;
    for _ in 0..size {
        let mut line = Vec::new();
        for _ in 0..size {
            seed = seed * 16807 % 2147483647;
            line.push(seed % 3 == 0);
        }
        cells.push(line);
    }
    for _ in 0..60 {
        let mut next = Vec::new();
        for row in 0..size {
            let above = &cells[(row + size - 1) % size];
            let here = &cells[row];
            let below = &cells[(row + 1) % size];
            let mut line = Vec::new();
            for column in 0..size {
                let left = if column == 0 { size - 1 } else { column - 1 };
                let right = if column == size - 1 { 0 } else { column + 1 };
                let mut around = 0;
                around += i64::from(above[left]);
                around += i64::from(above[column]);
                around += i64::from(above[right]);
                around += i64::from(here[left]);
                around += i64::from(here[right]);
                around += i64::from(below[left]);
                around += i64::from(below[column]);
                around += i64::from(below[right]);
                line.push(around == 3 || around == 2 && here[column]);
            }
            next.push(line);
        }
        cells = next;
    }
    let alive: usize = cells.iter().map(|line| line.iter().filter(|cell| **cell).count()).sum();
    println!("{alive}");
}
