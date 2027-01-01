use std::collections::HashMap;

enum Event {
    Opened(String, i64),
    Paid(String, String, i64),
    Raised(String, i64),
    Closed(String),
}

#[derive(Clone)]
struct Account {
    name: String,
    limit: i64,
    balance: i64,
    moves: i64,
    is_open: bool,
}

impl Account {
    fn pays(&self, amount: i64) -> bool {
        self.is_open && self.balance + self.limit >= amount
    }

    fn change(&mut self, amount: i64) {
        self.balance += amount;
        self.moves += 1;
    }
}

#[derive(Default)]
struct Ledger {
    accounts: HashMap<String, Account>,
    refused: i64,
}

impl Ledger {
    fn apply(&mut self, event: Event) {
        match event {
            Event::Opened(name, limit) => {
                let account = Account { name: name.clone(), limit, balance: 0, moves: 0, is_open: true };
                self.accounts.insert(name, account);
            }
            Event::Paid(from, to, amount) => self.pay(&from, &to, amount),
            Event::Raised(name, limit) => {
                if let Some(account) = self.accounts.get_mut(&name) {
                    account.limit = limit;
                }
            }
            Event::Closed(name) => {
                if let Some(account) = self.accounts.get_mut(&name) {
                    account.is_open = false;
                }
            }
        }
    }

    fn pay(&mut self, from: &str, to: &str, amount: i64) {
        let payer = self.accounts.get(from).cloned();
        let paid = self.accounts.get(to).cloned();
        let (Some(mut payer), Some(mut paid)) = (payer, paid) else {
            self.refused += 1;
            return;
        };
        if !payer.pays(amount) || !paid.is_open {
            self.refused += 1;
            return;
        }
        payer.change(-amount);
        self.accounts.insert(from.to_string(), payer);
        paid.change(amount);
        self.accounts.insert(to.to_string(), paid);
    }

    fn richest(&self, count: usize) -> Vec<&Account> {
        let mut accounts: Vec<&Account> = self.accounts.values().collect();
        accounts.sort_by_key(|account| -account.balance);
        accounts.truncate(count);
        accounts
    }
}

fn events() -> Vec<Event> {
    let mut events = Vec::new();
    for index in 0..1000 {
        events.push(Event::Opened(format!("account {index}"), index * 10));
    }
    let mut seed: i64 = 5;
    for index in 0..200000 {
        seed = (seed * 1103515245 + 12345) % 2147483648;
        let from = seed / 32 % 1000;
        let to = seed / 32768 % 1000;
        events.push(match index % 1000 {
            998 => Event::Raised(format!("account {from}"), seed % 5000),
            999 => Event::Closed(format!("account {from}")),
            _ => Event::Paid(format!("account {from}"), format!("account {to}"), seed % 97),
        });
    }
    events
}

fn main() {
    let mut ledger = Ledger::default();
    for event in events() {
        ledger.apply(event);
    }
    for account in ledger.richest(5) {
        println!("{}: {} in {} moves", account.name, account.balance, account.moves);
    }
    let open = ledger.accounts.values().filter(|account| account.is_open).count();
    println!("{open} open, {} refused", ledger.refused);
}
