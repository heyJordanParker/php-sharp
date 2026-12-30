#[derive(Clone, Copy)]
struct Color {
    red: f64,
    green: f64,
    blue: f64,
}

impl Color {
    fn mixed(self, other: Color, part: f64) -> Color {
        Color {
            red: self.red * (1.0 - part) + other.red * part,
            green: self.green * (1.0 - part) + other.green * part,
            blue: self.blue * (1.0 - part) + other.blue * part,
        }
    }
}

fn main() {
    let mut image = Vec::new();
    let mut x = 13i64;
    for _ in 0..20000 {
        x = x * 48271 % 2147483647;
        image.push(Color {
            red: (x % 256) as f64 / 255.0,
            green: (x / 256 % 256) as f64 / 255.0,
            blue: (x / 65536 % 256) as f64 / 255.0,
        });
    }
    let over = Color { red: 0.2, green: 0.4, blue: 0.9 };
    for _ in 0..10 {
        image = image.iter().map(|color| color.mixed(over, 0.1)).collect();
        for i in 1..image.len() {
            image[i] = image[i].mixed(image[i - 1], 0.25);
        }
    }
    let sum = image.iter().fold(0.0, |total, color| total + color.red + color.green * 2.0 + color.blue * 3.0);
    println!("{}", (sum * 1000000.0).round() / 1000000.0);
}
