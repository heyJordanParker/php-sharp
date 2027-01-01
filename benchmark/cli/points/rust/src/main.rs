#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

impl Point {
    fn moved(self, dx: f64, dy: f64) -> Point {
        Point { x: self.x + dx, y: self.y + dy }
    }

    fn squared(self) -> f64 {
        self.x * self.x + self.y * self.y
    }
}

fn main() {
    let mut points = Vec::new();
    for index in 0..1_000_000 {
        points.push(Point { x: (index % 1000) as f64, y: (index / 1000) as f64 });
    }
    for _ in 0..20 {
        points = points.iter().map(|point| point.moved(0.5, -0.25)).collect();
    }
    let near: Vec<Point> = points.iter().copied().filter(|point| point.squared() < 250000.0).collect();
    println!("{} {}", near.len(), near.iter().map(|point| point.x).sum::<f64>() as i64);
}
