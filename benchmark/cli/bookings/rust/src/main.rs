use chrono::{Datelike, Days, NaiveDate};
use std::collections::HashMap;

struct Booking {
    room: String,
    from: NaiveDate,
    until: NaiveDate,
    guests: i64,
}

impl Booking {
    fn read(line: &str) -> Option<Booking> {
        let parts: Vec<&str> = line.split(';').collect();
        if parts.len() != 4 {
            return None;
        }
        let from = NaiveDate::parse_from_str(parts[1], "%Y-%m-%d").ok()?;
        let until = NaiveDate::parse_from_str(parts[2], "%Y-%m-%d").ok()?;
        let guests = parts[3].parse().ok()?;
        if until <= from {
            return None;
        }
        Some(Booking { room: parts[0].to_string(), from, until, guests })
    }
}

fn lines() -> Vec<String> {
    let start = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
    let mut lines = Vec::new();
    let mut seed: i64 = 7;
    for index in 0..30000 {
        seed = (seed * 1103515245 + 12345) % 2147483648;
        let from = start + Days::new((seed / 64 % 700) as u64);
        let until = from + Days::new((seed / 512 % 9) as u64);
        let until = if index % 50 == 0 { "2025-02-30".to_string() } else { until.to_string() };
        lines.push(format!("room {};{from};{until};{}", seed % 200, seed % 4 + 1));
    }
    lines
}

fn main() {
    let mut rooms: HashMap<String, Vec<Booking>> = HashMap::new();
    let mut refused = 0;
    for line in lines() {
        match Booking::read(&line) {
            Some(booking) => rooms.entry(booking.room.clone()).or_default().push(booking),
            None => refused += 1,
        }
    }
    let mut months: HashMap<i64, i64> = HashMap::new();
    let mut weekdays: HashMap<String, i64> = HashMap::new();
    let mut clashes = 0;
    for bookings in rooms.values_mut() {
        bookings.sort_by_key(|booking| booking.from);
        let mut busy = bookings[0].from;
        for booking in bookings.iter() {
            if booking.from < busy {
                clashes += 1;
                continue;
            }
            busy = booking.until;
            *weekdays.entry(booking.from.format("%A").to_string()).or_insert(0) += 1;
            let mut night = booking.from;
            while night < booking.until {
                *months.entry(night.year() as i64 * 100 + night.month() as i64).or_insert(0) += booking.guests;
                night = night + Days::new(1);
            }
        }
    }
    println!("{refused} refused, {clashes} clashes in {} rooms", rooms.len());
    let mut sorted: Vec<_> = months.into_iter().collect();
    sorted.sort();
    for (month, nights) in sorted {
        println!("{month}: {nights}");
    }
    let mut sorted: Vec<_> = weekdays.into_iter().collect();
    sorted.sort();
    for (weekday, count) in sorted {
        println!("{weekday}: {count}");
    }
}
