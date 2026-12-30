use std::collections::HashMap;

struct Account {
    balance: i64,
    entries: Vec<i64>,
}

impl Account {
    fn book(&mut self, amount: i64) {
        self.balance += amount;
        self.entries.push(amount);
    }
}

fn main() {
    let mut accounts: HashMap<String, Account> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut x = 3i64;
    for _ in 0..1_000_000 {
        x = x * 48271 % 2147483647;
        let owner = format!("owner-{}", x % 5000);
        match accounts.get_mut(&owner) {
            Some(found) => found.book(x % 100),
            None => {
                let mut account = Account { balance: 0, entries: Vec::new() };
                account.book(x % 100);
                order.push(owner.clone());
                accounts.insert(owner, account);
            }
        }
    }
    let (mut best, mut most, mut entries) = ("", 0, 0);
    for owner in &order {
        let account = &accounts[owner];
        entries += account.entries.len();
        if account.balance > most {
            most = account.balance;
            best = owner;
        }
    }
    println!("{best} {most} {entries}");
}
