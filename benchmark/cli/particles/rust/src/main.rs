#[derive(Clone)]
struct Particle {
    x: f64,
    y: f64,
    speed_x: f64,
    speed_y: f64,
    bounces: i64,
}

impl Particle {
    fn moved(&self, time: f64) -> Particle {
        let next = Particle { x: self.x + self.speed_x * time, y: self.y + self.speed_y * time, ..self.clone() };
        if next.x < 0.0 || next.x > 100.0 {
            next.turned(-1.0, 1.0)
        } else if next.y < 0.0 || next.y > 100.0 {
            next.turned(1.0, -1.0)
        } else {
            next
        }
    }

    fn turned(&self, by_x: f64, by_y: f64) -> Particle {
        Particle {
            speed_x: self.speed_x * by_x,
            speed_y: self.speed_y * by_y,
            bounces: self.bounces + 1,
            ..self.clone()
        }
    }

    fn energy(&self) -> f64 {
        (self.speed_x * self.speed_x + self.speed_y * self.speed_y) / 2.0
    }
}

fn main() {
    let mut particles = Vec::new();
    for index in 0..5000 {
        particles.push(Particle {
            x: (index * 73 % 1000) as f64 / 10.0,
            y: (index * 31 % 1000) as f64 / 10.0,
            speed_x: (index % 13 - 6) as f64,
            speed_y: (index % 7 - 3) as f64,
            bounces: 0,
        });
    }
    for _ in 0..400 {
        particles = particles.iter().map(|particle| particle.moved(0.1)).collect();
    }
    let bounces: i64 = particles.iter().map(|particle| particle.bounces).sum();
    let energy: f64 = particles.iter().map(|particle| particle.energy()).sum();
    let left = particles.iter().filter(|particle| particle.x < 50.0).count();
    println!("{bounces} bounces, {} energy, {left} on the left", (energy * 1000.0).round() / 1000.0);
}
