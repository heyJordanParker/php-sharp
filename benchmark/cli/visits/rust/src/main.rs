trait Shape {
    fn area(&self) -> f64;
    fn scaled(&self, by: f64) -> Box<dyn Shape>;
    fn name(&self) -> String;
}

struct Circle(f64);
struct Rect(f64, f64);
struct Group(Vec<Box<dyn Shape>>);

impl Shape for Circle {
    fn area(&self) -> f64 {
        self.0 * self.0 * 3.14159
    }
    fn scaled(&self, by: f64) -> Box<dyn Shape> {
        Box::new(Circle(self.0 * by))
    }
    fn name(&self) -> String {
        "circle".to_owned()
    }
}

impl Shape for Rect {
    fn area(&self) -> f64 {
        self.0 * self.1
    }
    fn scaled(&self, by: f64) -> Box<dyn Shape> {
        Box::new(Rect(self.0 * by, self.1 * by))
    }
    fn name(&self) -> String {
        if self.0 == self.1 { "square" } else { "box" }.to_owned()
    }
}

impl Shape for Group {
    fn area(&self) -> f64 {
        self.0.iter().map(|shape| shape.area()).sum()
    }
    fn scaled(&self, by: f64) -> Box<dyn Shape> {
        Box::new(Group(self.0.iter().map(|shape| shape.scaled(by)).collect()))
    }
    fn name(&self) -> String {
        self.0.iter().map(|shape| shape.name()).collect::<Vec<_>>().join("+")
    }
}

fn main() {
    let mut groups: Vec<Box<dyn Shape>> = Vec::new();
    let mut part: Vec<Box<dyn Shape>> = Vec::new();
    for i in 0..3000 {
        let size = f64::from(i % 17) + 1.0;
        part.push(if i % 3 == 0 { Box::new(Circle(size)) } else { Box::new(Rect(size, f64::from(i % 5) + 1.0)) });
        if part.len() == 10 {
            groups.push(Box::new(Group(std::mem::take(&mut part))));
        }
    }
    let mut sum = 0.0;
    let mut letters = 0;
    for round in 0..60 {
        let by = if round % 2 == 0 { 1.25 } else { 0.8 };
        groups = groups.iter().map(|group| group.scaled(by)).collect();
        sum += groups.iter().map(|group| group.area()).sum::<f64>();
        letters += groups[round].name().len();
    }
    println!("{} {letters}", (sum * 100.0).round() / 100.0);
}
