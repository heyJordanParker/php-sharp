use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Place {
    x: i64,
    y: i64,
}

impl Place {
    fn moved(self, x: i64, y: i64) -> Self {
        Self { x: self.x + x, y: self.y + y }
    }
}

fn main() {
    let mut visits: HashMap<Place, i64> = HashMap::new();
    let mut place = Place { x: 0, y: 0 };
    let mut x = 5i64;
    for _ in 0..500_000 {
        x = x * 48271 % 2147483647;
        place = match x % 4 {
            0 => place.moved(1, 0),
            1 => place.moved(-1, 0),
            2 => place.moved(0, 1),
            _ => place.moved(0, -1),
        };
        *visits.entry(place).or_insert(0) += 1;
    }
    let most = visits.values().max().unwrap();
    println!("{} {most} {} {}", visits.len(), place.x, place.y);
}
