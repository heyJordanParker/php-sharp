use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Phase {
    Red,
    Green,
    Yellow,
}

struct Light {
    long: i64,
    short: i64,
    phase: Phase,
    left: i64,
}

impl Light {
    fn tick(&mut self) -> Phase {
        self.left -= 1;
        if self.left <= 0 {
            (self.phase, self.left) = match self.phase {
                Phase::Red => (Phase::Green, self.long),
                Phase::Green => (Phase::Yellow, self.short),
                Phase::Yellow => (Phase::Red, self.long + self.short),
            };
        }
        self.phase
    }
}

fn main() {
    let mut lights: Vec<Light> =
        (0..200).map(|i| Light { long: i % 7 + 3, short: i % 3 + 1, phase: Phase::Red, left: 1 }).collect();
    let mut seen: HashMap<Phase, i64> = HashMap::new();
    let mut passed = 0;
    for tick in 0..3000 {
        for light in &mut lights {
            let phase = light.tick();
            passed += match phase {
                Phase::Red => 0,
                Phase::Green => 2,
                Phase::Yellow => 1,
            };
            if tick % 100 == 0 {
                *seen.entry(phase).or_insert(0) += 1;
            }
        }
    }
    let count = |phase| seen.get(&phase).copied().unwrap_or(0);
    println!("{passed} {} {} {}", count(Phase::Red), count(Phase::Green), count(Phase::Yellow));
}
