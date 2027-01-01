use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

trait Listener {
    fn hear(&self, amount: i64);
}

struct Total(Cell<i64>);
struct Longest(Cell<i64>);

impl Listener for Total {
    fn hear(&self, amount: i64) {
        self.0.set(self.0.get() + amount);
    }
}

impl Listener for Longest {
    fn hear(&self, amount: i64) {
        self.0.set(self.0.get().max(amount));
    }
}

struct Hub {
    listeners: HashMap<String, Vec<Rc<dyn Listener>>>,
}

impl Hub {
    fn on(&mut self, kind: &str, listener: Rc<dyn Listener>) {
        self.listeners.entry(kind.to_string()).or_default().push(listener);
    }

    fn tell(&self, kind: &str, amount: i64) -> i64 {
        let Some(listeners) = self.listeners.get(kind) else {
            return 0;
        };
        for listener in listeners {
            listener.hear(amount);
        }
        listeners.len() as i64
    }
}

fn main() {
    let (total, longest) = (Rc::new(Total(Cell::new(0))), Rc::new(Longest(Cell::new(0))));
    let mut hub = Hub { listeners: HashMap::new() };
    hub.on("paid", total.clone());
    hub.on("paid", longest.clone());
    hub.on("sent", longest.clone());
    let kinds = ["paid", "sent", "lost"];
    let mut x = 11i64;
    let mut heard = 0;
    for _ in 0..120000 {
        x = x * 48271 % 2147483647;
        heard += hub.tell(kinds[(x % 3) as usize], x % 500);
    }
    println!("{} {} {heard}", total.0.get(), longest.0.get());
}
