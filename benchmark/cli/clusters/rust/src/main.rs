#[derive(Clone, Copy)]
struct Place {
    x: f64,
    y: f64,
}

impl Place {
    fn far(self, other: Place) -> f64 {
        let across = self.x - other.x;
        let down = self.y - other.y;
        across * across + down * down
    }
}

fn nearest(centres: &[Place], place: Place) -> usize {
    let mut near = 0;
    let mut least = centres[0].far(place);
    for (i, centre) in centres.iter().enumerate().skip(1) {
        let far = centre.far(place);
        if far < least {
            least = far;
            near = i;
        }
    }
    near
}

fn main() {
    let mut places = Vec::new();
    let mut x = 23i64;
    for _ in 0..5000 {
        x = x * 48271 % 2147483647;
        let across = (x % 10000) as f64 / 10.0;
        x = x * 48271 % 2147483647;
        places.push(Place { x: across, y: (x % 10000) as f64 / 10.0 });
    }
    let mut centres = places[..12].to_vec();
    let mut last = 0;
    for _ in 0..15 {
        let mut sums = vec![(0.0, 0.0, 0i64); centres.len()];
        for &place in &places {
            let near = nearest(&centres, place);
            sums[near].0 += place.x;
            sums[near].1 += place.y;
            sums[near].2 += 1;
            last = near;
        }
        for (centre, sum) in centres.iter_mut().zip(&sums) {
            if sum.2 > 0 {
                *centre = Place { x: sum.0 / sum.2 as f64, y: sum.1 / sum.2 as f64 };
            }
        }
    }
    let mut sum = 0.0;
    for centre in &centres {
        sum += centre.x * 3.0 + centre.y;
    }
    println!("{} {last}", (sum * 10000.0f64).round() / 10000.0);
}
