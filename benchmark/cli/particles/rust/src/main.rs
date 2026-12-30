struct Particle {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
}

impl Particle {
    fn step(&mut self, by: f64) {
        self.vy -= 9.81 * by;
        self.x += self.vx * by;
        self.y += self.vy * by;
        if self.y < 0.0 {
            self.y = -self.y;
            self.vy = -self.vy * 0.9;
        }
        if self.x < 0.0 || self.x > 100.0 {
            self.vx = -self.vx;
        }
    }

    fn energy(&self) -> f64 {
        0.5 * (self.vx * self.vx + self.vy * self.vy) + 9.81 * self.y
    }
}

fn main() {
    let mut particles = Vec::new();
    let mut x = 29i64;
    for _ in 0..2000 {
        x = x * 48271 % 2147483647;
        particles.push(Particle {
            x: (x % 1000) as f64 / 10.0,
            y: (x / 1000 % 1000) as f64 / 10.0,
            vx: (x % 21) as f64 - 10.0,
            vy: (x % 11) as f64 - 5.0,
        });
    }
    for _ in 0..1000 {
        for particle in &mut particles {
            particle.step(0.01);
        }
    }
    let energy: f64 = particles.iter().map(Particle::energy).sum();
    println!("{energy:.4}");
}
