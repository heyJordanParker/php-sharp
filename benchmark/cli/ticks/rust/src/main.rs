trait Part {
    fn passes(&mut self, held: i64, turn: i64) -> i64;
    fn total(&self) -> i64;
}

struct Pump {
    strength: i64,
    moved: i64,
}

struct Tank {
    room: i64,
    level: i64,
}

struct Valve {
    every: i64,
    opened: i64,
}

impl Part for Pump {
    fn passes(&mut self, held: i64, _: i64) -> i64 {
        self.moved += self.strength;
        held + self.strength
    }

    fn total(&self) -> i64 {
        self.moved
    }
}

impl Part for Tank {
    fn passes(&mut self, held: i64, _: i64) -> i64 {
        self.level += held;
        if self.level > self.room {
            let over = self.level - self.room;
            self.level = self.room / 2;
            return over;
        }
        0
    }

    fn total(&self) -> i64 {
        self.level
    }
}

impl Part for Valve {
    fn passes(&mut self, held: i64, turn: i64) -> i64 {
        if turn % self.every == 0 {
            self.opened += 1;
            return held;
        }
        held / 2
    }

    fn total(&self) -> i64 {
        self.opened
    }
}

fn main() {
    let mut parts: Vec<Box<dyn Part>> = Vec::new();
    for i in 0..300i64 {
        parts.push(match i % 3 {
            0 => Box::new(Pump { strength: i % 7 + 1, moved: 0 }),
            1 => Box::new(Tank { room: 50 + i % 11, level: 0 }),
            _ => Box::new(Valve { every: i % 5 + 2, opened: 0 }),
        });
    }
    let mut flow = 0;
    for turn in 0..20000i64 {
        let mut held = turn % 17;
        for part in &mut parts {
            held = part.passes(held, turn);
        }
        flow = (flow + held) % 1000003;
    }
    println!("{flow} {}", parts.iter().map(|part| part.total()).sum::<i64>());
}
