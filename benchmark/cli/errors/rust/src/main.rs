use std::fmt;

#[derive(Debug)]
struct Shortfall {
    message: String,
    missing: i64,
}

impl fmt::Display for Shortfall {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.write_str(&self.message)
    }
}

impl std::error::Error for Shortfall {}

struct Account {
    balance: i64,
}

impl Account {
    fn withdraw(&mut self, amount: i64) -> Result<(), Box<Shortfall>> {
        if amount > self.balance {
            let missing = amount - self.balance;

            return Err(Box::new(Shortfall { message: format!("{missing} are missing"), missing }));
        }
        self.balance -= amount;

        Ok(())
    }
}

fn pay(account: &mut Account, amount: i64) -> Result<(), Box<Shortfall>> {
    account.withdraw(amount)
}

fn main() {
    let mut account = Account { balance: 1000 };
    let (mut missing, mut failed, mut x) = (0, 0, 1i64);
    for _ in 0..1_000_000 {
        x = x * 48271 % 2147483647;
        if let Err(shortfall) = pay(&mut account, x % 100) {
            failed += 1;
            missing += shortfall.missing;
            account.balance += 500;
        }
    }
    println!("{failed} {missing} {}", account.balance);
}
