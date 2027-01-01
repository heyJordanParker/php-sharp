#[derive(Clone, Copy)]
enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

struct Shift {
    day: Weekday,
    pause: i64,
}

fn hours(day: Weekday) -> i64 {
    match day {
        Weekday::Monday => 8,
        Weekday::Tuesday => 7,
        Weekday::Wednesday => 8,
        Weekday::Thursday => 10,
        Weekday::Friday => 6,
        Weekday::Saturday => 4,
        Weekday::Sunday => 0,
    }
}

fn is_open(day: Weekday) -> bool {
    !matches!(day, Weekday::Wednesday | Weekday::Sunday)
}

fn named(day: Weekday) -> &'static str {
    match day {
        Weekday::Monday => "mon",
        Weekday::Tuesday => "tues",
        Weekday::Wednesday => "wednes",
        Weekday::Thursday => "thurs",
        Weekday::Friday => "fri",
        Weekday::Saturday => "satur",
        Weekday::Sunday => "sun",
    }
}

fn main() {
    let days = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ];
    let mut x = 97i64;
    let shifts: Vec<Shift> = (0..1000)
        .map(|_| {
            x = x * 48271 % 2147483647;
            Shift { day: days[(x % 7) as usize], pause: x % 90 }
        })
        .collect();
    let (mut worked, mut open, mut length) = (0, 0, 0);
    for _ in 0..300 {
        for shift in &shifts {
            worked += hours(shift.day) * 60 - shift.pause;
            if is_open(shift.day) {
                open += 1;
            }
            length += named(shift.day).len();
        }
    }
    println!("{worked} {open} {length}");
}
