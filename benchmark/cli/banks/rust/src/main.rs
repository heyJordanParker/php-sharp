use std::collections::HashMap;

struct Account {
    owner: String,
    balance: i64,
    history: Vec<i64>,
}

impl Account {
    fn change(&mut self, amount: i64) -> bool {
        if self.balance + amount < 0 {
            return false;
        }
        self.balance += amount;
        self.history.push(amount);
        true
    }
}

fn main() {
    let mut accounts: HashMap<String, Account> = HashMap::new();
    let mut order = Vec::new();
    let mut x = 7i64;
    for i in 0..500 {
        let name = format!("user{i}");
        order.push(name.clone());
        accounts.insert(name.clone(), Account { owner: name, balance: 0, history: Vec::new() });
    }
    let mut refused = 0;
    for i in 0..60000 {
        x = x * 48271 % 2147483647;
        let from = format!("user{}", x % 500);
        x = x * 48271 % 2147483647;
        let to = format!("user{}", x % 500);
        let amount = x % 90;
        if i < 5000 || accounts.get_mut(&from).unwrap().change(-amount) {
            accounts.get_mut(&to).unwrap().change(amount);
        } else {
            refused += 1;
        }
    }
    let (mut sum, mut moves) = (0i64, 0);
    for name in &order {
        let account = &accounts[name];
        sum = (sum * 31 + account.balance + account.owner.len() as i64) % 1000000007;
        moves += account.history.len();
    }
    println!("{refused} {sum} {moves}");
}
