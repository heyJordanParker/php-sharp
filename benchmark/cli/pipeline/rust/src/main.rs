use std::collections::HashMap;

#[derive(Clone)]
#[allow(dead_code)]
struct Reading {
    sensor: String,
    time: i64,
    value: f64,
}

trait Stage {
    fn run(&self, readings: Vec<Reading>) -> Vec<Reading>;
}

struct Clip {
    low: f64,
    high: f64,
}

impl Stage for Clip {
    fn run(&self, readings: Vec<Reading>) -> Vec<Reading> {
        readings.into_iter().filter(|reading| reading.value >= self.low && reading.value <= self.high).collect()
    }
}

struct Smooth {
    width: usize,
}

fn grouped(readings: Vec<Reading>) -> Vec<Vec<Reading>> {
    let mut places: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<Vec<Reading>> = Vec::new();
    for reading in readings {
        let place = *places.entry(reading.sensor.clone()).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[place].push(reading);
    }
    groups
}

impl Stage for Smooth {
    fn run(&self, readings: Vec<Reading>) -> Vec<Reading> {
        grouped(readings).into_iter().flat_map(|group| self.smoothed(group)).collect()
    }
}

impl Smooth {
    fn smoothed(&self, group: Vec<Reading>) -> Vec<Reading> {
        let mut smoothed = Vec::new();
        let mut sum = 0.0;
        for (index, reading) in group.iter().enumerate() {
            sum += reading.value;
            if index >= self.width {
                sum -= group[index - self.width].value;
            }
            let count = if index < self.width { index + 1 } else { self.width };
            smoothed.push(Reading { value: sum / count as f64, ..reading.clone() });
        }
        smoothed
    }
}

struct Scale {
    factors: HashMap<String, f64>,
}

impl Stage for Scale {
    fn run(&self, readings: Vec<Reading>) -> Vec<Reading> {
        readings
            .into_iter()
            .map(|reading| {
                let factor = self.factors.get(&reading.sensor).copied().unwrap_or(1.0);
                Reading { value: reading.value * factor, ..reading }
            })
            .collect()
    }
}

fn rounded(value: f64, places: i32) -> f64 {
    let unit = 10f64.powi(places);
    (value * unit).round() / unit
}

fn main() {
    let mut readings = Vec::new();
    for index in 0..120000i64 {
        readings.push(Reading {
            sensor: format!("sensor {}", index % 24),
            time: index,
            value: (index * 7919 % 1000) as f64 / 10.0,
        });
    }
    let mut factors = HashMap::new();
    for index in (0..24).step_by(2) {
        factors.insert(format!("sensor {index}"), 1.0 + index as f64 / 10.0);
    }
    let stages: Vec<Box<dyn Stage>> = vec![
        Box::new(Clip { low: 2.0, high: 95.0 }),
        Box::new(Smooth { width: 5 }),
        Box::new(Scale { factors }),
        Box::new(Clip { low: 10.0, high: 180.0 }),
        Box::new(Smooth { width: 3 }),
    ];
    for stage in &stages {
        readings = stage.run(readings);
        let sum: f64 = readings.iter().map(|reading| reading.value).sum();
        println!("{} {}", readings.len(), rounded(sum, 3));
    }
    let highest: Vec<String> = grouped(readings)
        .iter()
        .map(|group| {
            let highest = group.iter().map(|reading| reading.value).fold(f64::MIN, f64::max);
            format!("{} {}", group[0].sensor, rounded(highest, 2))
        })
        .collect();
    println!("{}", highest[..4].join(", "));
}
