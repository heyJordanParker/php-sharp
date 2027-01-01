struct Picture {
    rows: Vec<Vec<f64>>,
}

impl Picture {
    fn drawn(width: usize, height: usize) -> Self {
        let row = |y: usize| (0..width).map(|x| ((x * 7 + y * 13) % 256) as f64).collect();
        Self { rows: (0..height).map(row).collect() }
    }

    fn folded(&self, kernel: &[Vec<f64>]) -> Self {
        let half = kernel.len() as i64 / 2;
        let height = self.rows.len() as i64;
        let width = self.rows[0].len() as i64;
        let mut folded = Vec::new();
        for y in 0..height {
            let mut row = Vec::new();
            for x in 0..width {
                let mut sum = 0.0;
                for (down, weights) in kernel.iter().enumerate() {
                    let from = &self.rows[(y + down as i64 - half).min(height - 1).max(0) as usize];
                    for (across, weight) in weights.iter().enumerate() {
                        sum += weight * from[(x + across as i64 - half).min(width - 1).max(0) as usize];
                    }
                }
                row.push(sum);
            }
            folded.push(row);
        }
        Self { rows: folded }
    }

    fn brightness(&self) -> f64 {
        self.rows.iter().map(|row| row.iter().sum::<f64>()).sum::<f64>() / (self.rows.len() * self.rows[0].len()) as f64
    }
}

fn main() {
    let soft = vec![
        vec![1.0 / 16.0, 2.0 / 16.0, 1.0 / 16.0],
        vec![2.0 / 16.0, 4.0 / 16.0, 2.0 / 16.0],
        vec![1.0 / 16.0, 2.0 / 16.0, 1.0 / 16.0],
    ];
    let edges = vec![vec![0.0, -1.0, 0.0], vec![-1.0, 4.0, -1.0], vec![0.0, -1.0, 0.0]];
    let mut picture = Picture::drawn(400, 300);
    for _ in 0..5 {
        picture = picture.folded(&soft);
    }
    println!("{:.4}", picture.brightness());
    let lines = picture.folded(&edges);
    println!("{:.6} {:.6} {:.6}", lines.brightness(), lines.rows[40][17], picture.rows[299][399]);
}
