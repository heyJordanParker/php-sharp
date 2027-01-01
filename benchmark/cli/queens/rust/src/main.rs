struct Board {
    size: usize,
}

impl Board {
    fn placed(&self, columns: &[usize]) -> Vec<Vec<usize>> {
        if columns.len() == self.size {
            return vec![columns.to_vec()];
        }
        let mut found = Vec::new();
        for column in 0..self.size {
            if Self::is_free(columns, column) {
                let mut next = columns.to_vec();
                next.push(column);
                found.extend(self.placed(&next));
            }
        }
        found
    }

    fn is_free(columns: &[usize], column: usize) -> bool {
        let row = columns.len();
        columns.iter().enumerate().all(|(index, &taken)| taken != column && taken.abs_diff(column) != row - index)
    }

    fn drawn(&self, columns: &[usize]) -> Vec<String> {
        columns.iter().map(|&column| ".".repeat(column) + "Q" + &".".repeat(self.size - column - 1)).collect()
    }
}

fn main() {
    let board = Board { size: 9 };
    let solutions = board.placed(&[]);
    println!("{} solutions", solutions.len());
    for line in board.drawn(solutions.last().unwrap()) {
        println!("{line}");
    }
}
