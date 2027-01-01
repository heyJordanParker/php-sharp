trait Figure {
    fn area(&self) -> f64;
    fn width(&self) -> f64;
    fn name(&self) -> String;
    fn fits(&self, width: f64) -> bool {
        self.width() <= width
    }
}

struct Circle(f64);
struct Block(f64, f64);
struct Square(f64);

impl Figure for Circle {
    fn area(&self) -> f64 {
        3.14159 * self.0 * self.0
    }
    fn width(&self) -> f64 {
        self.0 * 2.0
    }
    fn name(&self) -> String {
        "circle".to_string()
    }
}

impl Figure for Block {
    fn area(&self) -> f64 {
        self.0 * self.1
    }
    fn width(&self) -> f64 {
        self.0
    }
    fn name(&self) -> String {
        "box".to_string()
    }
}

impl Figure for Square {
    fn area(&self) -> f64 {
        self.0 * self.0
    }
    fn width(&self) -> f64 {
        self.0
    }
    fn name(&self) -> String {
        "square".to_string()
    }
}

fn main() {
    let mut figures: Vec<Box<dyn Figure>> = Vec::new();
    for i in 1..=300 {
        let i = i as f64;
        match i as i64 % 3 {
            0 => figures.push(Box::new(Circle(i * 0.5))),
            1 => figures.push(Box::new(Block(i * 0.25, i * 0.75))),
            _ => figures.push(Box::new(Square(i * 0.3))),
        }
    }
    let mut sum = 0.0;
    for _ in 0..500 {
        for figure in &figures {
            sum += figure.area() * 0.001;
            if figure.fits(40.0) {
                sum += 1.0;
            }
        }
    }
    let mut names: Vec<String> = Vec::new();
    for figure in &figures {
        let name = figure.name();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    println!("{} {}", sum as i64, names.join(","));
}
