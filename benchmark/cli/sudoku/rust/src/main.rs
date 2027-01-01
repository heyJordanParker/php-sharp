struct Solver {
    cells: Vec<usize>,
    tries: u64,
}

impl Solver {
    fn new(puzzle: &str) -> Self {
        Self { cells: puzzle.chars().map(|sign| sign.to_digit(10).unwrap_or(0) as usize).collect(), tries: 0 }
    }

    fn solved(&mut self) -> Option<String> {
        self.fill().then(|| self.cells.iter().map(|digit| digit.to_string()).collect())
    }

    fn fill(&mut self) -> bool {
        let mut place = None;
        let mut fewest = Vec::new();
        for cell in 0..81 {
            if self.cells[cell] != 0 {
                continue;
            }
            let fits = self.digits(cell);
            if place.is_none() || fits.len() < fewest.len() {
                place = Some(cell);
                fewest = fits;
            }
        }
        let Some(place) = place else {
            return true;
        };
        for digit in fewest {
            self.tries += 1;
            self.cells[place] = digit;
            if self.fill() {
                return true;
            }
        }
        self.cells[place] = 0;
        false
    }

    fn digits(&self, cell: usize) -> Vec<usize> {
        let (row, column) = (cell / 9, cell % 9);
        let corner = row / 3 * 27 + column / 3 * 3;
        let mut used = vec![false; 10];
        for index in 0..9 {
            used[self.cells[row * 9 + index]] = true;
            used[self.cells[index * 9 + column]] = true;
            used[self.cells[corner + index / 3 * 9 + index % 3]] = true;
        }
        (1..=9).filter(|digit| !used[*digit]).collect()
    }
}

fn main() {
    let puzzles = [
        "4.....8.5.3..........7......2.....6.....8.4......1.......6.3.7.5..2.....1.4......",
        "..............3.85..1.2.......5.7.....4...1...9.......5......73..2.1........4...9",
        "8..........36......7..9.2...5...7.......457.....1...3...1....68..85...1..9....4..",
    ];
    for puzzle in puzzles {
        let mut solver = Solver::new(puzzle);
        let solved = solver.solved();
        println!("{} {}", solved.as_deref().unwrap_or("none"), solver.tries);
    }
}
