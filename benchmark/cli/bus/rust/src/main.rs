use std::collections::HashMap;

trait Handler {
    fn handle(&mut self, name: &str, amount: i64);
}

#[derive(Default)]
struct Total {
    sums: HashMap<String, i64>,
}

impl Handler for Total {
    fn handle(&mut self, name: &str, amount: i64) {
        if let Some(sum) = self.sums.get_mut(name) {
            *sum += amount;
        } else {
            self.sums.insert(name.to_owned(), amount);
        }
    }
}

#[derive(Default)]
struct Journal {
    lines: Vec<String>,
}

impl Handler for Journal {
    fn handle(&mut self, name: &str, amount: i64) {
        if amount > 990 {
            self.lines.push(format!("{name}: {amount}"));
        }
    }
}

fn main() {
    let (mut total, mut journal) = (Total::default(), Journal::default());
    let names = ["opened", "paid", "sent", "closed"];
    let mut x = 1i64;
    {
        let mut handlers: Vec<Box<dyn Handler + '_>> = vec![Box::new(&mut total), Box::new(&mut journal)];
        for _ in 0..1000000 {
            x = x * 48271 % 2147483647;
            for handler in &mut handlers {
                handler.handle(names[(x % 4) as usize], x % 1000);
            }
        }
    }
    for name in names {
        println!("{name} {}", total.sums[name]);
    }
    println!("{}", journal.lines.len());
}

impl<T: Handler> Handler for &mut T {
    fn handle(&mut self, name: &str, amount: i64) {
        (**self).handle(name, amount);
    }
}
