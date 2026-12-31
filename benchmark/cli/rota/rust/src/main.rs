use std::collections::HashMap;

use chrono::{Datelike, Days, Months, NaiveDate, Weekday};

fn main() {
    let start = NaiveDate::from_ymd_opt(2020, 1, 31).unwrap();
    let people = ["ada", "grace", "linus", "ken", "barbara"];
    let mut turns: HashMap<String, i64> = HashMap::new();
    let mut working = 0;
    for day in 0..40000 {
        let date = start + Days::new(day);
        if matches!(date.weekday(), Weekday::Sat | Weekday::Sun) {
            continue;
        }
        let person = people[working % 5];
        working += 1;
        *turns.entry(format!("{}-{} {person}", date.year(), date.month())).or_default() += 1;
    }
    println!("{working} days, {} turns, {}", turns.len(), turns.get("2021-3 ken").unwrap_or(&0));
    let due: Vec<String> = (0..1200).map(|month| (start + Months::new(month)).to_string()).collect();
    println!("{}", due[..5].join(" "));
    let (mut longest, mut last) = (0, start);
    for text in &due {
        let date: NaiveDate = text.parse().unwrap();
        longest = longest.max((date - last).num_days());
        last = date;
    }
    println!("{longest} {last} {}", last.format("%B"));
}
