use std::collections::BTreeMap;

struct Account {
    name: String,
    balance: i64,
    moves: i64,
}

struct TooLittle;

impl Account {
    fn put(&mut self, amount: i64) {
        self.balance += amount;
        self.moves += 1;
    }

    fn take(&mut self, amount: i64) -> Result<(), TooLittle> {
        if amount > self.balance {
            return Err(TooLittle);
        }
        self.balance -= amount;
        self.moves += 1;
        Ok(())
    }
}

fn main() {
    let mut accounts: BTreeMap<String, Account> = BTreeMap::new();
    for name in ["ann", "bob", "cid", "dee", "eve"] {
        accounts.insert(name.to_string(), Account { name: name.to_string(), balance: 0, moves: 0 });
    }
    let names: Vec<String> = accounts.keys().cloned().collect();
    let mut refused = 0;
    let mut x = 17i64;
    for turn in 0..40000 {
        x = x * 48271 % 2147483647;
        let from = &names[(x % 5) as usize];
        let to = &names[(x / 5 % 5) as usize];
        let amount = x / 25 % 500;
        if turn % 4 == 0 {
            accounts.get_mut(to).unwrap().put(amount * 2);
        } else {
            match accounts.get_mut(from).unwrap().take(amount) {
                Ok(()) => accounts.get_mut(to).unwrap().put(amount),
                Err(TooLittle) => refused += 1,
            }
        }
    }
    for account in accounts.values() {
        println!("{:<5}{} {}", account.name, account.balance, account.moves);
    }
    println!("{refused}");
}
