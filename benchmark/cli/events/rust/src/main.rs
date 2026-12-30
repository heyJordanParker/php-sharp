use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

type Listener = Box<dyn Fn(i64)>;

#[derive(Default)]
struct Bus {
    listeners: HashMap<String, Vec<Listener>>,
}

impl Bus {
    fn on(&mut self, name: &str, listener: Listener) {
        self.listeners.entry(name.to_owned()).or_default().push(listener);
    }

    fn emit(&self, name: &str, value: i64) {
        for listener in self.listeners.get(name).into_iter().flatten() {
            listener(value);
        }
    }
}

#[derive(Default)]
struct Counter {
    count: Cell<i64>,
}

impl Counter {
    fn add(&self, by: i64) {
        self.count.set((self.count.get() * 31 + by) % 1_000_003);
    }
}

fn main() {
    let mut bus = Bus::default();
    let names = ["created", "updated", "deleted", "read"];
    let mut counters = Vec::new();
    for i in 0..12i64 {
        let counter = Rc::new(Counter::default());
        counters.push(Rc::clone(&counter));
        bus.on(names[(i % 4) as usize], Box::new(move |value| counter.add(value + i % 4)));
    }
    for i in 0..1_000_000i64 {
        bus.emit(names[(i % 4) as usize], i);
    }
    println!("{}", counters.iter().map(|counter| counter.count.get()).sum::<i64>());
}
