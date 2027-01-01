struct Building {
    left: i64,
    right: i64,
    height: i64,
}

fn skyline(buildings: &[Building]) -> Vec<(i64, i64)> {
    let mut places: Vec<i64> = buildings.iter().flat_map(|building| [building.left, building.right]).collect();
    places.sort_unstable();
    places.dedup();
    let mut line = Vec::new();
    let mut last = 0;
    for place in places {
        let height = buildings
            .iter()
            .filter(|building| building.left <= place && place < building.right)
            .map(|building| building.height)
            .max()
            .unwrap_or(0);
        if height != last {
            line.push((place, height));
            last = height;
        }
    }
    line
}

fn main() {
    let (mut x, mut sum) = (3i64, 0);
    for _ in 0..300 {
        let mut buildings = Vec::new();
        for _ in 0..40 {
            x = x * 48271 % 2147483647;
            let left = x % 500;
            buildings.push(Building { left, right: left + x / 500 % 60 + 1, height: x / 30000 % 90 + 1 });
        }
        for (place, height) in skyline(&buildings) {
            sum = (sum * 7 + place * 3 + height) % 1000003;
        }
    }
    println!("{sum}");
}
