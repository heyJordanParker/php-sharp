use std::collections::HashMap;

use chrono::{DateTime, SecondsFormat, TimeDelta, Timelike, Utc};
use chrono_tz::Tz;

fn main() {
    let names = ["Europe/Sofia", "America/New_York", "Asia/Tokyo", "Australia/Sydney"];
    let zones: Vec<Tz> = names.iter().map(|name| name.parse().unwrap()).collect();
    let start: DateTime<Utc> = "2026-01-01T00:00:00Z".parse().unwrap();
    let mut meetings = Vec::new();
    let mut hours: HashMap<u32, i64> = HashMap::new();
    for index in 0..20000 {
        let local = (start + TimeDelta::minutes(index * 47)).with_timezone(&zones[index as usize % 4]);
        *hours.entry(local.hour()).or_default() += 1;
        meetings.push(local.to_rfc3339_opts(SecondsFormat::Secs, true));
    }
    println!("{} {} {}", meetings[0], meetings[19999], hours[&9]);
    let mut gap = TimeDelta::zero();
    let mut last = start;
    for text in &meetings {
        let instant: DateTime<Utc> = text.parse().unwrap();
        gap += instant - last;
        last = instant;
    }
    println!("{} hours, {}", gap.num_hours(), last.to_rfc3339_opts(SecondsFormat::Secs, true));
}
