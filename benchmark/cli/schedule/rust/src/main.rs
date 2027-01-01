use std::collections::HashMap;
use std::collections::HashSet;

use chrono::Datelike;
use chrono::Days;
use chrono::NaiveDate;
use chrono::Weekday;

struct Shift {
    worker: String,
    day: NaiveDate,
    hours: i64,
}

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

fn is_free(day: NaiveDate, holidays: &HashSet<NaiveDate>) -> bool {
    matches!(day.weekday(), Weekday::Sat | Weekday::Sun) || holidays.contains(&day)
}

fn shifts(holidays: &HashSet<NaiveDate>) -> Vec<Shift> {
    let mut shifts = Vec::new();
    let mut day = date(2020, 1, 1);
    let end = date(2030, 1, 1);
    let mut turn = 0;
    while day < end {
        if !is_free(day, holidays) {
            for _ in 0..8 {
                shifts.push(Shift { worker: format!("worker {}", turn % 23), day, hours: 6 + turn % 4 });
                turn += 1;
            }
        }
        day = day + Days::new(1);
    }
    shifts
}

fn main() {
    let mut holidays = HashSet::new();
    for year in 2020..2030 {
        holidays.insert(date(year, 1, 1));
        holidays.insert(date(year, 5, 1));
        holidays.insert(date(year, 12, 25));
    }
    let shifts = shifts(&holidays);
    let mut order = Vec::new();
    let mut months: HashMap<String, i64> = HashMap::new();
    for shift in &shifts {
        let month = format!("{}-{:02}", shift.day.year(), shift.day.month());
        *months.entry(month.clone()).or_insert_with(|| {
            order.push(month);
            0
        }) += shift.hours;
    }
    let mut busiest: Vec<(&String, i64)> = order.iter().map(|month| (month, months[month])).collect();
    busiest.sort_by_key(|(_, hours)| -hours);
    for (month, hours) in busiest.iter().take(3) {
        println!("{month}: {hours} hours");
    }
    let mut workers = Vec::new();
    let mut groups: HashMap<String, Vec<&Shift>> = HashMap::new();
    for shift in &shifts {
        groups
            .entry(shift.worker.clone())
            .or_insert_with(|| {
                workers.push(shift.worker.clone());
                Vec::new()
            })
            .push(shift);
    }
    for worker in workers {
        let own = &groups[&worker];
        let gap = own.windows(2).map(|pair| (pair[1].day - pair[0].day).num_days()).max().unwrap_or(0);
        let hours: i64 = own.iter().map(|shift| shift.hours).sum();
        println!("{worker}: {hours} hours, {gap} days off, until {}", own.last().unwrap().day);
    }
}
