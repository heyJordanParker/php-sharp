use std::collections::VecDeque;

struct Reading {
    #[expect(dead_code)]
    sensor: i64,
    #[expect(dead_code)]
    time: i64,
    value: f64,
}

struct Sensors {
    count: i64,
}

impl Sensors {
    fn readings(&self, turns: i64) -> impl Iterator<Item = Reading> {
        let mut seed = 13i64;
        (0..turns).flat_map(|time| (0..self.count).map(move |sensor| (sensor, time))).map(move |(sensor, time)| {
            seed = seed * 16807 % 2147483647;
            Reading { sensor, time, value: (seed % 1000) as f64 / 10.0 }
        })
    }
}

fn averages(readings: impl Iterator<Item = Reading>, size: usize) -> impl Iterator<Item = f64> {
    let mut window = VecDeque::new();
    let mut sum = 0.0;
    readings.map(move |reading| {
        window.push_back(reading.value);
        sum += reading.value;
        if window.len() > size {
            sum -= window.pop_front().unwrap();
        }
        sum / window.len() as f64
    })
}

fn main() {
    let sensors = Sensors { count: 50 };
    let above = sensors.readings(20000).filter(|reading| reading.value > 25.0);
    let (mut count, mut sum, mut highest) = (0, 0.0, 0.0f64);
    for average in averages(above, 16) {
        count += 1;
        sum += average;
        highest = highest.max(average);
    }
    println!("{count} {} {}", sum as i64, (highest * 1000.0) as i64);
}
