use std::collections::HashMap;

#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

impl Point {
    fn distance(self, other: Self) -> f64 {
        (self.x - other.x).powi(2) + (self.y - other.y).powi(2)
    }
}

struct Clusters {
    points: Vec<Point>,
    centers: Vec<Point>,
}

impl Clusters {
    fn nearest(&self, point: Point) -> usize {
        let mut nearest = 0;
        for index in 1..self.centers.len() {
            if point.distance(self.centers[index]) < point.distance(self.centers[nearest]) {
                nearest = index;
            }
        }
        nearest
    }

    fn step(&mut self) -> bool {
        let mut groups: HashMap<usize, Vec<Point>> = HashMap::new();
        for point in &self.points {
            groups.entry(self.nearest(*point)).or_default().push(*point);
        }
        let mut moved = false;
        for (index, members) in groups {
            let sum = members
                .iter()
                .fold(Point { x: 0.0, y: 0.0 }, |sum, point| Point { x: sum.x + point.x, y: sum.y + point.y });
            let count = members.len() as f64;
            let center = Point { x: sum.x / count, y: sum.y / count };
            if center.distance(self.centers[index]) > 0.0001 {
                moved = true;
            }
            self.centers[index] = center;
        }
        moved
    }
}

fn main() {
    let mut points = Vec::new();
    let mut seed: i64 = 3;
    for _ in 0..40000 {
        seed = seed * 16807 % 2147483647;
        let x = (seed % 1000) as f64 / 10.0;
        seed = seed * 16807 % 2147483647;
        let y = (seed % 1000) as f64 / 10.0;
        points.push(Point { x: x + (seed % 7 * 100) as f64, y: y + (seed % 5 * 100) as f64 });
    }
    let centers = points[..12].to_vec();
    let mut clusters = Clusters { points, centers };
    let mut steps = 1;
    while clusters.step() && steps < 60 {
        steps += 1;
    }
    println!("{steps}");
    for center in &clusters.centers {
        println!("{} {}", (center.x * 100.0).round(), (center.y * 100.0).round());
    }
}
