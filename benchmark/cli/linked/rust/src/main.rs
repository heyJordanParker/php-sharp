struct Link<T> {
    value: T,
    next: Option<Box<Link<T>>>,
}

struct Chain<T> {
    first: Option<Box<Link<T>>>,
    count: usize,
}

impl<T: Clone> Chain<T> {
    fn new() -> Self {
        Chain { first: None, count: 0 }
    }

    fn push(&mut self, value: T) {
        self.first = Some(Box::new(Link { value, next: self.first.take() }));
        self.count += 1;
    }

    fn reverse(&mut self) {
        let mut before = None;
        let mut link = self.first.take();
        while let Some(mut held) = link {
            link = held.next.take();
            held.next = before;
            before = Some(held);
        }
        self.first = before;
    }

    fn remove_where(&mut self, predicate: impl Fn(&T) -> bool) -> usize {
        let mut removed = 0;
        let mut at = &mut self.first;
        while at.is_some() {
            if predicate(&at.as_ref().unwrap().value) {
                *at = at.take().unwrap().next;
                removed += 1;
            } else {
                at = &mut at.as_mut().unwrap().next;
            }
        }
        self.count -= removed;
        removed
    }

    fn to_list(&self) -> Vec<T> {
        let mut values = Vec::new();
        let mut link = &self.first;
        while let Some(held) = link {
            values.push(held.value.clone());
            link = &held.next;
        }
        values
    }
}

impl<T> Drop for Chain<T> {
    fn drop(&mut self) {
        let mut link = self.first.take();
        while let Some(mut held) = link {
            link = held.next.take();
        }
    }
}

fn main() {
    let mut numbers = Chain::new();
    let mut seed = 23i64;
    for _ in 0..200000 {
        seed = seed * 16807 % 2147483647;
        numbers.push(seed % 1000);
    }
    numbers.reverse();
    let removed = numbers.remove_where(|number| number % 3 == 0);
    let list = numbers.to_list();
    println!("{removed} gone, {} left, {} to {}", numbers.count, list[0], list[numbers.count - 1]);
    let mut names = Chain::new();
    for index in 0..50000 {
        names.push(format!("name {}", index * 7 % 50000));
    }
    names.reverse();
    let removed = names.remove_where(|name: &String| name.ends_with('5'));
    println!("{removed} gone, {}", names.to_list()[1]);
}
