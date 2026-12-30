#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

impl std::ops::Add for Point {
    type Output = Point;

    fn add(self, other: Point) -> Point {
        Point { x: self.x + other.x, y: self.y + other.y }
    }
}

impl Point {
    fn scaled(self, by: f64) -> Point {
        Point { x: self.x * by, y: self.y * by }
    }

    fn distance(self, other: Point) -> f64 {
        let (dx, dy) = (self.x - other.x, self.y - other.y);
        (dx * dx + dy * dy).sqrt()
    }
}

fn main() {
    let mut points = Vec::new();
    let mut x = 17i64;
    for _ in 0..2000 {
        x = x * 48271 % 2147483647;
        points.push(Point { x: (x % 1000) as f64 / 10.0, y: (x / 1000 % 1000) as f64 / 10.0 });
    }
    let mut centres = points[..5].to_vec();
    for _ in 0..20 {
        let mut sums = vec![Point { x: 0.0, y: 0.0 }; centres.len()];
        let mut counts = vec![0i64; centres.len()];
        for point in &points {
            let mut nearest = 0;
            let mut least = point.distance(centres[0]);
            for (i, centre) in centres.iter().enumerate().skip(1) {
                let distance = point.distance(*centre);
                if distance < least {
                    least = distance;
                    nearest = i;
                }
            }
            sums[nearest] = sums[nearest] + *point;
            counts[nearest] += 1;
        }
        for i in 0..centres.len() {
            if counts[i] != 0 {
                centres[i] = sums[i].scaled(1.0 / counts[i] as f64);
            }
        }
    }
    let total: f64 = centres.iter().map(|centre| centre.x + centre.y).sum();
    println!("{total:.6}");
}
