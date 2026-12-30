struct Point {
    x: i64,
    y: i64,
}

fn main() {
    let mut points = Vec::new();
    let mut x = 7i64;
    for i in 0..1000000i64 {
        x = x * 48271 % 2147483647;
        points.push(Point { x: x % 1000, y: i });
    }
    let mut sum = 0i64;
    for point in &points {
        sum = (sum * 3 + point.x * point.y) % 1000000007;
    }
    let mut far = &points[0];
    for point in &points {
        if point.x * 1000 + point.y % 1000 > far.x * 1000 + far.y % 1000 {
            far = point;
        }
    }
    println!("{sum} {} {}", far.x, far.y);
}
