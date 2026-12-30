use std::ops::{Add, Mul, Sub};

#[derive(Clone, Copy)]
struct Vector {
    x: f64,
    y: f64,
    z: f64,
}

const fn of(x: f64, y: f64, z: f64) -> Vector {
    Vector { x, y, z }
}

impl Add for Vector {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        of(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl Sub for Vector {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        of(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

impl Mul<f64> for Vector {
    type Output = Self;
    fn mul(self, by: f64) -> Self {
        of(self.x * by, self.y * by, self.z * by)
    }
}

impl Vector {
    fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    fn unit(self) -> Self {
        self * (1.0 / self.dot(self).sqrt())
    }

    fn mirrored(self, normal: Self) -> Self {
        self - normal * (2.0 * self.dot(normal))
    }
}

struct Sphere {
    center: Vector,
    radius: f64,
    color: Vector,
    shine: f64,
}

impl Sphere {
    fn reached(&self, from: Vector, way: Vector) -> Option<f64> {
        let off = from - self.center;
        let half = off.dot(way);
        let under = half * half - off.dot(off) + self.radius * self.radius;
        if under < 0.0 {
            return None;
        }
        let near = -half - under.sqrt();
        (near > 0.0001).then_some(near)
    }
}

fn seen(spheres: &[Sphere], from: Vector, way: Vector, depth: i64) -> Vector {
    let mut nearest = -1.0;
    let mut found: Option<&Sphere> = None;
    for sphere in spheres {
        if let Some(far) = sphere.reached(from, way) {
            if found.is_none() || far < nearest {
                nearest = far;
                found = Some(sphere);
            }
        }
    }
    let Some(sphere) = found else {
        let height = 0.5 * (way.y + 1.0);
        return of(1.0, 1.0, 1.0) * (1.0 - height) + of(0.5, 0.7, 1.0) * height;
    };
    let spot = from + way * nearest;
    let normal = (spot - sphere.center).unit();
    let light = normal.dot(of(0.5, 0.8, -0.4));
    let own = sphere.color * (0.1 + if light > 0.0 { light } else { 0.0 });
    if depth == 0 {
        return own;
    }
    let other = seen(spheres, spot, way.mirrored(normal), depth - 1);
    own * (1.0 - sphere.shine) + other * sphere.shine
}

fn main() {
    let spheres = [
        Sphere { center: of(0.0, 0.0, 4.0), radius: 1.0, color: of(1.0, 0.3, 0.2), shine: 0.4 },
        Sphere { center: of(1.5, 0.5, 5.0), radius: 1.2, color: of(0.2, 0.9, 0.3), shine: 0.3 },
        Sphere { center: of(-1.6, 0.2, 3.5), radius: 0.7, color: of(0.2, 0.4, 1.0), shine: 0.5 },
        Sphere { center: of(0.0, -101.2, 4.0), radius: 100.0, color: of(0.8, 0.8, 0.7), shine: 0.1 },
    ];
    let mut sum = of(0.0, 0.0, 0.0);
    for row in 0..100i64 {
        for column in 0..160i64 {
            let way = of((column - 80) as f64 / 80.0, (50 - row) as f64 / 80.0, 1.5).unit();
            sum = sum + seen(&spheres, of(0.0, 0.0, 0.0), way, 4);
        }
    }
    let round = |value: f64| (value * 1e6).round() / 1e6;
    println!("{} {} {}", round(sum.x), round(sum.y), round(sum.z));
}
