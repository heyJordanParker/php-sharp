struct Board {
    size: i64,
    columns: Vec<bool>,
    rising: Vec<bool>,
    falling: Vec<bool>,
}

impl Board {
    fn new(size: i64) -> Self {
        let empty = vec![false; size as usize * 2];

        Self { size, columns: empty.clone(), rising: empty.clone(), falling: empty }
    }

    fn solutions(&mut self, row: i64) -> i64 {
        if row == self.size {
            return 1;
        }
        let mut found = 0;
        for column in 0..self.size {
            let (up, down) = ((row + column) as usize, (row - column + self.size - 1) as usize);
            let column = column as usize;
            if self.columns[column] || self.rising[up] || self.falling[down] {
                continue;
            }
            self.columns[column] = true;
            self.rising[up] = true;
            self.falling[down] = true;
            found += self.solutions(row + 1);
            self.columns[column] = false;
            self.rising[up] = false;
            self.falling[down] = false;
        }

        found
    }
}

fn main() {
    println!("{}", Board::new(10).solutions(0));
}
