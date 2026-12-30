use std::ops::{Add, Sub};

#[derive(Clone, Copy)]
struct Vector {
    x: f64,
    y: f64,
    z: f64,
}

impl Vector {
    fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    fn times(self, by: f64) -> Self {
        Self::new(self.x * by, self.y * by, self.z * by)
    }

    fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    fn unit(self) -> Self {
        self.times(1.0 / self.dot(self).sqrt())
    }
}

impl Add for Vector {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl Sub for Vector {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

struct Sphere {
    center: Vector,
    radius: f64,
    light: f64,
}

impl Sphere {
    fn hit(&self, from: Vector, direction: Vector) -> Option<f64> {
        let offset = from - self.center;
        let half = offset.dot(direction);
        let inside = half * half - offset.dot(offset) + self.radius * self.radius;
        if inside < 0.0 {
            return None;
        }
        let near = -half - inside.sqrt();

        (near > 0.001).then_some(near)
    }
}

fn traced(spheres: &[Sphere], from: Vector, direction: Vector, depth: i64) -> f64 {
    let mut nearest = None;
    let mut distance = 1_000_000.0;
    for sphere in spheres {
        if let Some(found) = sphere.hit(from, direction)
            && found < distance
        {
            nearest = Some(sphere);
            distance = found;
        }
    }
    let Some(held) = nearest else {
        return 0.5 * (direction.y + 1.0);
    };
    let point = from + direction.times(distance);
    let normal = (point - held.center).unit();
    let lit = normal.dot(Vector::new(0.5, 0.7, -0.5));
    let own = held.light * if lit > 0.0 { lit } else { 0.0 };
    if depth == 0 {
        return own;
    }
    let reflected = direction - normal.times(2.0 * direction.dot(normal));

    own * 0.7 + 0.3 * traced(spheres, point, reflected, depth - 1)
}

fn main() {
    let spheres: Vec<Sphere> = (0..12)
        .map(|i| {
            let at = i as f64;

            Sphere { center: Vector::new(at - 6.0, (i % 3) as f64 - 1.0, (8 + i % 4) as f64), radius: 1.0, light: 0.5 + at / 24.0 }
        })
        .collect();
    let eye = Vector::new(0.0, 0.0, -3.0);
    let mut total = 0.0;
    for y in 0..300i64 {
        for x in 0..300i64 {
            let direction = Vector::new((x - 150) as f64 / 150.0, (150 - y) as f64 / 150.0, 1.5).unit();
            total += traced(&spheres, eye, direction, 3);
        }
    }
    println!("{}", (total * 1000.0) as i64);
}
