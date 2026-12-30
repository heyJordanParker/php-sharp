#[derive(Clone, Copy)]
struct Spot {
    x: i64,
    y: i64,
}

impl Spot {
    fn turn(self, one: Spot, two: Spot) -> i64 {
        (one.x - self.x) * (two.y - self.y) - (one.y - self.y) * (two.x - self.x)
    }
}

fn half<'a>(spots: impl Iterator<Item = &'a Spot>) -> Vec<Spot> {
    let mut kept: Vec<Spot> = Vec::new();
    for &spot in spots {
        while kept.len() >= 2 && kept[kept.len() - 2].turn(kept[kept.len() - 1], spot) <= 0 {
            kept.pop();
        }
        kept.push(spot);
    }
    kept.pop();
    kept
}

fn around(mut spots: Vec<Spot>) -> Vec<Spot> {
    spots.sort_by(|one, two| one.x.cmp(&two.x).then(one.y.cmp(&two.y)));
    let mut hull = half(spots.iter());
    hull.extend(half(spots.iter().rev()));
    hull
}

fn main() {
    let mut sum = 0i64;
    let mut x = 17i64;
    for _ in 0..20 {
        let mut spots = Vec::new();
        for _ in 0..3000 {
            x = x * 48271 % 2147483647;
            let across = x % 10000;
            x = x * 48271 % 2147483647;
            spots.push(Spot { x: across, y: x % 10000 });
        }
        let hull = around(spots);
        let mut area = 0;
        for i in 0..hull.len() {
            let next = hull[(i + 1) % hull.len()];
            area += hull[i].x * next.y - next.x * hull[i].y;
        }
        sum = (sum + area + hull.len() as i64) % 1000000007;
    }
    println!("{sum}");
}
