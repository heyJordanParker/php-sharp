struct Grid {
    size: usize,
    cells: Vec<f64>,
}

impl Grid {
    fn made(size: usize, seed: i64) -> Self {
        let mut x = seed;
        let cells = (0..size * size)
            .map(|_| {
                x = x * 48271 % 2147483647;
                (x % 100) as f64 / 50.0
            })
            .collect();
        Grid { size, cells }
    }

    fn at(&self, row: usize, column: usize) -> f64 {
        self.cells[row * self.size + column]
    }

    fn times(&self, other: &Grid) -> Grid {
        let mut cells = Vec::with_capacity(self.cells.len());
        for row in 0..self.size {
            for column in 0..self.size {
                let mut sum = 0.0;
                for k in 0..self.size {
                    sum += self.at(row, k) * other.at(k, column);
                }
                cells.push(sum);
            }
        }
        Grid { size: self.size, cells }
    }

    fn turned(&self) -> Grid {
        let cells = (0..self.size * self.size).map(|i| self.at(i % self.size, i / self.size)).collect();
        Grid { size: self.size, cells }
    }

    fn scaled(&self, by: f64) -> Grid {
        Grid { size: self.size, cells: self.cells.iter().map(|cell| cell * by).collect() }
    }

    fn plus(&self, other: &Grid) -> Grid {
        Grid { size: self.size, cells: self.cells.iter().zip(&other.cells).map(|(one, two)| one + two).collect() }
    }

    fn trace(&self) -> f64 {
        (0..self.size).map(|i| self.at(i, i)).sum()
    }
}

fn main() {
    let mut one = Grid::made(48, 3);
    let two = Grid::made(48, 7);
    for _ in 0..8 {
        one = one.times(&two).turned().scaled(0.02).plus(&two);
    }
    println!("{} {}", (one.trace() * 1000.0) as i64, (one.at(3, 5) * 1000.0) as i64);
}
