use std::collections::BTreeMap;

use chrono::Datelike;
use chrono::Days;
use chrono::NaiveDate;

struct Entry {
    day: NaiveDate,
    amount: i64,
}

struct Held {
    owner: String,
    balance: i64,
    entries: Vec<Entry>,
}

trait Account {
    fn held(&self) -> &Held;
    fn held_mut(&mut self) -> &mut Held;
    fn available(&self) -> i64;
    fn interest(&self, days: i64) -> i64;

    fn deposit(&mut self, amount: i64, day: NaiveDate) -> Result<(), String> {
        if amount <= 0 {
            return Err(format!("{amount} is no deposit"));
        }
        let held = self.held_mut();
        held.balance += amount;
        held.entries.push(Entry { day, amount });
        Ok(())
    }

    fn withdraw(&mut self, amount: i64, day: NaiveDate) -> Result<(), String> {
        let available = self.available();
        let held = self.held_mut();
        if amount > available {
            return Err(format!("{} has {available}", held.owner));
        }
        held.balance -= amount;
        held.entries.push(Entry { day, amount: -amount });
        Ok(())
    }
}

struct Savings {
    held: Held,
    rate: i64,
}

impl Account for Savings {
    fn held(&self) -> &Held {
        &self.held
    }

    fn held_mut(&mut self) -> &mut Held {
        &mut self.held
    }

    fn available(&self) -> i64 {
        self.held.balance
    }

    fn interest(&self, days: i64) -> i64 {
        (self.held.balance * self.rate * days).div_euclid(3650000)
    }
}

struct Checking {
    held: Held,
    limit: i64,
}

impl Account for Checking {
    fn held(&self) -> &Held {
        &self.held
    }

    fn held_mut(&mut self) -> &mut Held {
        &mut self.held
    }

    fn available(&self) -> i64 {
        self.held.balance + self.limit
    }

    fn interest(&self, days: i64) -> i64 {
        if self.held.balance < 0 { (self.held.balance * 1200 * days).div_euclid(3650000) } else { 0 }
    }
}

#[derive(Default)]
struct Bank {
    accounts: Vec<Box<dyn Account>>,
    refused: i64,
}

impl Bank {
    fn transfer(&mut self, from: usize, to: usize, amount: i64, day: NaiveDate) {
        let moved =
            self.accounts[from].withdraw(amount, day).and_then(|()| self.accounts[to].deposit(amount, day));
        if moved.is_err() {
            self.refused += 1;
        }
    }

    fn month(&mut self, day: NaiveDate) {
        for account in &mut self.accounts {
            let interest = account.interest(30);
            if interest > 0 {
                account.deposit(interest, day).unwrap();
            }
        }
    }

    fn months(&self) -> BTreeMap<i64, i64> {
        let mut months = BTreeMap::new();
        for account in &self.accounts {
            for entry in &account.held().entries {
                if entry.amount > 0 {
                    let month = i64::from(entry.day.year()) * 100 + i64::from(entry.day.month());
                    *months.entry(month).or_default() += entry.amount;
                }
            }
        }
        months
    }
}

fn main() {
    let mut bank = Bank::default();
    let start = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    for index in 0..1000 {
        let held = |owner: String| Held { owner, balance: 0, entries: Vec::new() };
        let mut account: Box<dyn Account> = if index % 3 == 0 {
            Box::new(Savings { held: held(format!("saver {index}")), rate: 250 })
        } else {
            Box::new(Checking { held: held(format!("owner {index}")), limit: 50000 })
        };
        account.deposit(100000 + index, start).unwrap();
        bank.accounts.push(account);
    }
    let mut seed = 21i64;
    let mut day = start;
    for _ in 0..365 {
        for _ in 0..800 {
            seed = seed * 16807 % 2147483647;
            let from = (seed % 1000) as usize;
            bank.transfer(from, ((seed + 1 + seed % 7) % 1000) as usize, seed % 40000 + 1, day);
        }
        day = day + Days::new(1);
        if day.day() == 1 {
            bank.month(day);
        }
    }
    let total: i64 = bank.accounts.iter().map(|account| account.held().balance).sum();
    println!("{total} {}", bank.refused);
    for (month, moved) in bank.months() {
        println!("{month} {moved}");
    }
}
