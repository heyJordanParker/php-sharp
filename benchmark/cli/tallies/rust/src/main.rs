use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Default)]
struct Tally {
    totals: HashMap<String, i64>,
    calls: i64,
}

thread_local! {
    static TALLY: RefCell<Tally> = RefCell::default();
}

fn add(name: &str, amount: i64) {
    TALLY.with_borrow_mut(|tally| {
        tally.calls += 1;
        match tally.totals.get_mut(name) {
            Some(total) => *total += amount,
            None => {
                tally.totals.insert(name.to_owned(), amount);
            }
        }
    });
}

fn main() {
    let names = ["apple", "pear", "plum", "fig", "cherry", "quince", "melon", "grape"];
    let mut left = 0;
    let mut taken = |amount: i64| left += amount;
    for i in 0..300000i64 {
        add(names[(i * 7 % 8) as usize], i % 5);
        taken(i % 3);
    }
    let mut sum = left + TALLY.with_borrow(|tally| tally.calls);
    for name in names {
        sum = sum * 3 + TALLY.with_borrow(|tally| tally.totals.get(name).copied().unwrap_or(0));
    }
    println!("{sum}");
}
