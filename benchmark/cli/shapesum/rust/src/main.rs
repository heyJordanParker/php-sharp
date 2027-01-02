trait Solid {
    fn volume(&self) -> f64;
    fn name(&self) -> &'static str;
}

struct Ball(f64);
struct Block(f64, f64, f64);
struct Cone(f64, f64);

impl Solid for Ball {
    fn volume(&self) -> f64 {
        4.0 / 3.0 * 3.141592653589793 * self.0 * self.0 * self.0
    }
    fn name(&self) -> &'static str {
        "ball"
    }
}

impl Solid for Block {
    fn volume(&self) -> f64 {
        self.0 * self.1 * self.2
    }
    fn name(&self) -> &'static str {
        "box"
    }
}

impl Solid for Cone {
    fn volume(&self) -> f64 {
        3.141592653589793 * self.0 * self.0 * self.1 / 3.0
    }
    fn name(&self) -> &'static str {
        "cone"
    }
}

fn main() {
    let mut solids: Vec<Box<dyn Solid>> = Vec::new();
    for at in 0..3000 {
        solids.push(match at % 3 {
            0 => Box::new(Ball((at % 10) as f64 + 1.0)),
            1 => Box::new(Block((at % 7) as f64 + 1.0, (at % 5) as f64 + 1.0, 2.0)),
            _ => Box::new(Cone((at % 6) as f64 + 1.0, (at % 4) as f64 + 3.0)),
        });
    }
    let mut sum = 0.0;
    let mut counts: Vec<(&str, i64)> = Vec::new();
    for round in 0..20 {
        for solid in &solids {
            sum += solid.volume() * (round % 2 + 1) as f64;
            if round == 0 {
                match counts.iter_mut().find(|(name, _)| *name == solid.name()) {
                    Some(count) => count.1 += 1,
                    None => counts.push((solid.name(), 1)),
                }
            }
        }
    }
    let names: Vec<&str> = counts.iter().map(|(name, _)| *name).collect();
    println!("{} {}", (sum * 1000.0).round() / 1000.0, names.join(","));
}
