struct Board {
    cells: Vec<Vec<i64>>,
    score: i64,
}

impl Board {
    fn place(&mut self, at: usize, value: i64) -> bool {
        let mut free = 0;
        for row in &mut self.cells {
            for cell in row {
                if *cell == 0 {
                    if free == at {
                        *cell = value;
                        return true;
                    }
                    free += 1;
                }
            }
        }
        false
    }

    fn free(&self) -> usize {
        self.cells.iter().map(|row| row.iter().filter(|&&cell| cell == 0).count()).sum()
    }

    fn slide(&mut self) -> bool {
        let mut moved = false;
        for row in 0..self.cells.len() {
            let line = self.slid(row);
            if line != self.cells[row] {
                moved = true;
                self.cells[row] = line;
            }
        }
        moved
    }

    fn turn(&mut self) {
        let size = self.cells.len();
        let mut turned = Vec::new();
        for column in 0..size {
            let mut line = Vec::new();
            for row in (0..size).rev() {
                line.push(self.cells[row][column]);
            }
            turned.push(line);
        }
        self.cells = turned;
    }

    fn slid(&mut self, row: usize) -> Vec<i64> {
        let line = &self.cells[row];
        let mut kept: Vec<i64> = Vec::new();
        let mut last = 0;
        for &cell in line {
            if cell == 0 {
                continue;
            }
            if cell == last {
                *kept.last_mut().unwrap() = cell * 2;
                self.score += cell * 2;
                last = 0;
            } else {
                kept.push(cell);
                last = cell;
            }
        }
        kept.resize(line.len(), 0);
        kept
    }
}

fn main() {
    let mut x = 5i64;
    let mut sum = 0;
    for _ in 0..60 {
        let mut board = Board { cells: vec![vec![0; 4]; 4], score: 0 };
        board.place(3, 2);
        for _ in 0..400 {
            let mut moved = false;
            for _ in 0..4 {
                if !moved {
                    moved = board.slide();
                }
                board.turn();
            }
            if !moved {
                break;
            }
            x = x * 48271 % 2147483647;
            let free = board.free();
            if free > 0 {
                board.place(x as usize % free, if x % 10 == 0 { 4 } else { 2 });
            }
        }
        sum += board.score;
    }
    println!("{sum}");
}
