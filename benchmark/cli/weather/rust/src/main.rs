use std::collections::HashSet;

struct Reading {
    station: String,
    day: i64,
    degrees: i64,
}

fn main() {
    let mut readings = Vec::new();
    let mut x = 19i64;
    for at in 0..6000 {
        x = x * 48271 % 2147483647;
        readings.push(Reading { station: format!("station{}", x % 12), day: at % 365, degrees: x / 12 % 400 - 100 });
    }
    let mut groups: Vec<(&str, Vec<&Reading>)> = Vec::new();
    let mut places = std::collections::HashMap::new();
    for reading in &readings {
        let place = *places.entry(reading.station.as_str()).or_insert_with(|| {
            groups.push((&reading.station, Vec::new()));
            groups.len() - 1
        });
        groups[place].1.push(reading);
    }
    for (station, all) in &groups {
        let warmest = all.iter().rev().max_by_key(|reading| reading.degrees).unwrap();
        let coldest = all.iter().min_by_key(|reading| reading.degrees).unwrap();
        let mean = all.iter().map(|reading| reading.degrees).sum::<i64>() as f64 / all.len() as f64;
        let frost: HashSet<i64> = all.iter().filter(|reading| reading.degrees < 0).map(|reading| reading.day).collect();
        println!(
            "{station:<10} {} on {}, {}, {}, {}",
            warmest.degrees, warmest.day, coldest.degrees, (mean * 100.0).round() / 100.0, frost.len()
        );
    }
}
