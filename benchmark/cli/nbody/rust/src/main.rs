struct Body {
    x: f64,
    y: f64,
    z: f64,
    vx: f64,
    vy: f64,
    vz: f64,
    mass: f64,
}

fn advance(bodies: &mut [Body], step: f64) {
    for i in 0..bodies.len() {
        let (head, tail) = bodies.split_at_mut(i + 1);
        let one = &mut head[i];
        for other in tail {
            let dx = one.x - other.x;
            let dy = one.y - other.y;
            let dz = one.z - other.z;
            let square = dx * dx + dy * dy + dz * dz;
            let pull = step / (square * square.sqrt());
            one.vx -= dx * other.mass * pull;
            one.vy -= dy * other.mass * pull;
            one.vz -= dz * other.mass * pull;
            other.vx += dx * one.mass * pull;
            other.vy += dy * one.mass * pull;
            other.vz += dz * one.mass * pull;
        }
    }
    for body in bodies {
        body.x += step * body.vx;
        body.y += step * body.vy;
        body.z += step * body.vz;
    }
}

fn energy(bodies: &[Body]) -> f64 {
    let mut energy = 0.0;
    for (i, one) in bodies.iter().enumerate() {
        energy += 0.5 * one.mass * (one.vx * one.vx + one.vy * one.vy + one.vz * one.vz);
        for other in &bodies[i + 1..] {
            let dx = one.x - other.x;
            let dy = one.y - other.y;
            let dz = one.z - other.z;
            energy -= one.mass * other.mass / (dx * dx + dy * dy + dz * dz).sqrt();
        }
    }
    energy
}

fn body(x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, mass: f64) -> Body {
    Body { x, y, z, vx, vy, vz, mass }
}

fn main() {
    let mut bodies = vec![
        body(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 39.47841760435743),
        body(4.84143144246472, -1.16032004402743, -0.10362204447112, 0.60632639299583, 2.81198684491626, -0.02521836165988, 0.03769367487039),
        body(8.34336671824458, 4.1247985641243, -0.40352341711432, -1.01077434617879, 1.8256623712304, 0.00841576137658, 0.01128632613196),
        body(12.8943695621391, -15.1111514016986, -0.2233075788927, 1.08279100644154, 0.86871301816961, -0.0108326374014, 0.00172372405706),
        body(15.3796971148509, -25.9193146099879, 0.17925877295037, 0.97909073224389, 0.59469899864767, -0.03475595554508, 0.00203368686992),
    ];
    println!("{}", (energy(&bodies) * 1000000000.0) as i64);
    for _ in 0..2000000 {
        advance(&mut bodies, 0.01);
    }
    println!("{}", (energy(&bodies) * 1000000000.0) as i64);
}
