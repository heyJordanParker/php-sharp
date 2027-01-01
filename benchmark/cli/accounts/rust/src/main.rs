use std::collections::HashMap;

struct Bank {
    accounts: HashMap<String, i64>,
}

impl Bank {
    fn held(&self, name: &str) -> Result<i64, String> {
        self.accounts.get(name).copied().ok_or_else(|| format!("no account {name}"))
    }

    fn transfer(&mut self, from: &str, to: &str, amount: i64) -> Result<(), String> {
        let held = self.held(from)?;
        if held < amount {
            return Err(format!("{from} holds {held}, and {amount} was asked for"));
        }
        let other = self.held(to)?;
        if from != to {
            *self.accounts.get_mut(from).unwrap() = held - amount;
            *self.accounts.get_mut(to).unwrap() = other + amount;
        }
        Ok(())
    }
}

fn main() {
    let mut bank = Bank { accounts: HashMap::new() };
    for i in 0..100 {
        bank.accounts.insert(format!("acc-{i}"), i * 100);
    }
    let mut x = 7i64;
    let mut refused = 0;
    for _ in 0..60000 {
        x = x * 48271 % 2147483647;
        if let Err(message) = bank.transfer(&format!("acc-{}", x % 103), &format!("acc-{}", x / 103 % 100), x % 900) {
            refused += message.len() % 7;
        }
    }
    let richest = (0..100).map(|i| format!("acc-{i}")).fold((String::new(), -1), |most, name| {
        let held = bank.accounts[&name];
        if held > most.1 { (name, held) } else { most }
    });
    println!("{refused} {} {}", bank.accounts.values().sum::<i64>(), richest.0);
}
