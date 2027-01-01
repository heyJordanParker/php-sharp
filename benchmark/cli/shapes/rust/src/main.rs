trait Shape {
    fn area(&self) -> f64;
    fn corners(&self) -> i64;
}

struct Circle(f64);
struct Square(f64);
struct Oblong(f64, f64);

impl Shape for Circle {
    fn area(&self) -> f64 {
        3.0 * self.0 * self.0
    }
    fn corners(&self) -> i64 {
        0
    }
}

impl Shape for Square {
    fn area(&self) -> f64 {
        self.0 * self.0
    }
    fn corners(&self) -> i64 {
        4
    }
}

impl Shape for Oblong {
    fn area(&self) -> f64 {
        self.0 * self.1
    }
    fn corners(&self) -> i64 {
        4
    }
}

fn main() {
    let mut shapes: Vec<Box<dyn Shape>> = Vec::new();
    for index in 0..1000000 {
        let size = (index % 100) as f64;
        if index % 3 == 0 {
            shapes.push(Box::new(Circle(size)));
        } else if index % 3 == 1 {
            shapes.push(Box::new(Square(size)));
        } else {
            shapes.push(Box::new(Oblong(size, size + 1.0)));
        }
    }
    let mut total = 0.0;
    for _ in 0..20 {
        for shape in &shapes {
            total += shape.area();
        }
    }
    let round = shapes.iter().filter(|shape| shape.corners() == 0).count();
    println!("{} {}", total as i64, round);
}
