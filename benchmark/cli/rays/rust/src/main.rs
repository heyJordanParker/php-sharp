use std::ops::Add;
use std::ops::Sub;

#[derive(Clone, Copy)]
struct Vector {
    x: f64,
    y: f64,
    z: f64,
}

const fn vector(x: f64, y: f64, z: f64) -> Vector {
    Vector { x, y, z }
}

impl Add for Vector {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        vector(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl Sub for Vector {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        vector(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

impl Vector {
    fn scaled(self, by: f64) -> Self {
        vector(self.x * by, self.y * by, self.z * by)
    }

    fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    fn normalized(self) -> Self {
        self.scaled(1.0 / self.length())
    }

    fn reflected(self, normal: Self) -> Self {
        self - normal.scaled(2.0 * self.dot(normal))
    }
}

#[derive(Clone, Copy)]
struct Ray {
    origin: Vector,
    direction: Vector,
}

impl Ray {
    fn at(self, distance: f64) -> Vector {
        self.origin + self.direction.scaled(distance)
    }
}

struct Hit {
    distance: f64,
    point: Vector,
    normal: Vector,
    color: Vector,
    shine: f64,
}

trait Shape {
    fn hit(&self, ray: Ray) -> Option<Hit>;
}

struct Ball {
    center: Vector,
    radius: f64,
    color: Vector,
    shine: f64,
}

impl Shape for Ball {
    fn hit(&self, ray: Ray) -> Option<Hit> {
        let offset = ray.origin - self.center;
        let half = offset.dot(ray.direction);
        let rest = half * half - offset.dot(offset) + self.radius * self.radius;
        if rest < 0.0 {
            return None;
        }
        let distance = -half - rest.sqrt();
        if distance < 0.0001 {
            return None;
        }
        let point = ray.at(distance);
        let normal = (point - self.center).normalized();
        Some(Hit { distance, point, normal, color: self.color, shine: self.shine })
    }
}

struct Floor {
    height: f64,
}

impl Shape for Floor {
    fn hit(&self, ray: Ray) -> Option<Hit> {
        if ray.direction.y > -0.0001 {
            return None;
        }
        let distance = (self.height - ray.origin.y) / ray.direction.y;
        if distance < 0.0001 {
            return None;
        }
        let point = ray.at(distance);
        let dark = (point.x.floor() + point.z.floor()) % 2.0 == 0.0;
        let color = if dark { vector(0.2, 0.2, 0.2) } else { vector(0.9, 0.9, 0.9) };
        Some(Hit { distance, point, normal: vector(0.0, 1.0, 0.0), color, shine: 0.1 })
    }
}

struct Scene {
    shapes: Vec<Box<dyn Shape>>,
    light: Vector,
}

impl Scene {
    fn color(&self, ray: Ray, depth: i64) -> Vector {
        let Some(hit) = self.nearest(ray) else {
            let height = 0.5 * (ray.direction.y + 1.0);
            return vector(1.0, 1.0, 1.0).scaled(1.0 - height) + vector(0.5, 0.7, 1.0).scaled(height);
        };
        let to_light = (self.light - hit.point).normalized();
        let is_free = self.nearest(Ray { origin: hit.point, direction: to_light }).is_none();
        let lit = if is_free { hit.normal.dot(to_light) } else { 0.0 };
        let own = hit.color.scaled(0.1 + 0.9 * lit.max(0.0));
        if depth == 0 {
            return own;
        }
        let mirrored = self.color(Ray { origin: hit.point, direction: ray.direction.reflected(hit.normal) }, depth - 1);
        own.scaled(1.0 - hit.shine) + mirrored.scaled(hit.shine)
    }

    fn nearest(&self, ray: Ray) -> Option<Hit> {
        let mut nearest: Option<Hit> = None;
        for shape in &self.shapes {
            if let Some(hit) = shape.hit(ray)
                && nearest.as_ref().is_none_or(|nearest| hit.distance < nearest.distance)
            {
                nearest = Some(hit);
            }
        }
        nearest
    }
}

fn main() {
    let mut shapes: Vec<Box<dyn Shape>> = vec![Box::new(Floor { height: -1.0 })];
    for ball in 0..7 {
        let at = f64::from(ball);
        shapes.push(Box::new(Ball {
            center: vector(at * 1.1 - 3.3, at % 2.0 * 0.8, at * 0.4),
            radius: 0.6,
            color: vector(0.1 * at + 0.2, 0.5, 0.9 - 0.1 * at),
            shine: 0.3,
        }));
    }
    let scene = Scene { shapes, light: vector(5.0, 8.0, -5.0) };
    let (width, height) = (320, 200);
    let mut sum = vector(0.0, 0.0, 0.0);
    let mut bright = 0;
    for row in 0..height {
        for column in 0..width {
            let x = (f64::from(column) - f64::from(width) / 2.0) / f64::from(height);
            let y = (f64::from(height) / 2.0 - f64::from(row)) / f64::from(height);
            let ray = Ray { origin: vector(0.0, 0.5, -5.0), direction: vector(x, y, 1.0).normalized() };
            let color = scene.color(ray, 3);
            sum = sum + color;
            bright += i64::from(color.length() > 1.0);
        }
    }
    println!("{} {} {} {bright}", (sum.x * 1000.0) as i64, (sum.y * 1000.0) as i64, (sum.z * 1000.0) as i64);
}
