struct Field {
    cells: Vec<Vec<i64>>,
}

impl Field {
    fn flood(&mut self, row: i64, column: i64) -> i64 {
        if row < 0
            || column < 0
            || row >= self.cells.len() as i64
            || column >= self.cells[0].len() as i64
            || self.cells[row as usize][column as usize] != 1
        {
            return 0;
        }
        self.cells[row as usize][column as usize] = 2;
        1 + self.flood(row - 1, column)
            + self.flood(row + 1, column)
            + self.flood(row, column - 1)
            + self.flood(row, column + 1)
    }
}

fn main() {
    let mut x = 67i64;
    let mut sum = 0;
    for _ in 0..30 {
        let cells = (0..30)
            .map(|_| {
                (0..40)
                    .map(|_| {
                        x = x * 48271 % 2147483647;
                        i64::from(x % 5 < 3)
                    })
                    .collect()
            })
            .collect();
        let mut field = Field { cells };
        let (mut count, mut most) = (0, 0);
        for row in 0..30 {
            for column in 0..40 {
                let size = field.flood(row, column);
                if size > 0 {
                    count += 1;
                    most = most.max(size);
                }
            }
        }
        sum = (sum * 31 + count * 1000 + most) % 1000003;
    }
    println!("{sum}");
}
