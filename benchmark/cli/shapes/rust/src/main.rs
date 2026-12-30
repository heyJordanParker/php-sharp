trait Shape {
    fn area(&self) -> f64;
    fn perimeter(&self) -> f64;
}

struct Circle {
    radius: f64,
}

struct Rectangle {
    width: f64,
    height: f64,
}

struct Square {
    side: f64,
}

impl Shape for Circle {
    fn area(&self) -> f64 {
        3.14159 * self.radius * self.radius
    }

    fn perimeter(&self) -> f64 {
        2.0 * 3.14159 * self.radius
    }
}

impl Shape for Rectangle {
    fn area(&self) -> f64 {
        self.width * self.height
    }

    fn perimeter(&self) -> f64 {
        2.0 * (self.width + self.height)
    }
}

impl Shape for Square {
    fn area(&self) -> f64 {
        self.side * self.side
    }

    fn perimeter(&self) -> f64 {
        4.0 * self.side
    }
}

fn shape(i: i64) -> Box<dyn Shape> {
    let size = (i % 100) as f64 + 1.0;
    match i % 3 {
        0 => Box::new(Circle { radius: size }),
        1 => Box::new(Rectangle { width: size, height: size + 2.0 }),
        _ => Box::new(Square { side: size }),
    }
}

fn main() {
    let shapes: Vec<Box<dyn Shape>> = (0..100_000i64).map(|i| shape(i * 7919 % 100_003)).collect();
    let (mut area, mut perimeter) = (0.0, 0.0);
    for _ in 0..100 {
        for shape in &shapes {
            area += shape.area();
            perimeter += shape.perimeter();
        }
    }
    println!("{} {}", area as i64, perimeter as i64);
}
