use chrono::{Datelike, Days, Months, NaiveDate};

fn length_of_month(date: NaiveDate) -> i64 {
    let first = date.with_day(1).unwrap();
    (first + Months::new(1) - first).num_days()
}

fn main() {
    let first = NaiveDate::from_ymd_opt(2000, 1, 31).unwrap();
    let mut sum = 0i64;
    let mut last = String::new();
    for i in 0..100_000u64 {
        let day = first + Days::new(i % 20_000);
        let later = day + Months::new((i % 25) as u32);
        sum += (later - day).num_days() + length_of_month(later);
        last = later.to_string();
        let read: NaiveDate = last.parse().unwrap();
        if read > day {
            sum += 1;
        }
    }
    println!("{sum} {last}");
}
