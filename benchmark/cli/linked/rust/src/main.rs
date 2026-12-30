struct Link<T> {
    value: T,
    next: Option<Box<Link<T>>>,
}

struct Chain<T> {
    first: Option<Box<Link<T>>>,
    count: usize,
}

impl<T> Chain<T> {
    fn new() -> Self {
        Chain { first: None, count: 0 }
    }

    fn push(&mut self, value: T) {
        self.first = Some(Box::new(Link { value, next: self.first.take() }));
        self.count += 1;
    }

    fn pop(&mut self) -> Option<T> {
        let link = self.first.take()?;
        self.first = link.next;
        self.count -= 1;
        Some(link.value)
    }

    fn elements(&self) -> impl Iterator<Item = &T> {
        let mut at = self.first.as_deref();
        std::iter::from_fn(move || {
            let link = at?;
            at = link.next.as_deref();
            Some(&link.value)
        })
    }
}

impl<T> Drop for Chain<T> {
    fn drop(&mut self) {
        while self.pop().is_some() {}
    }
}

fn main() {
    let mut numbers = Chain::new();
    let mut names = Chain::new();
    let mut sum = 0i64;
    for round in 0..60i64 {
        for i in 0..5000i64 {
            numbers.push(i * round);
            if i % 5 == 0 {
                names.push(format!("n{i}"));
            }
        }
        for _ in 0..4000 {
            sum += numbers.pop().unwrap_or(0);
        }
        for _ in 0..900 {
            sum += names.pop().unwrap_or_default().len() as i64;
        }
    }
    for value in numbers.elements() {
        sum = (sum * 7 + value) % 1000000007;
    }
    println!("{sum} {} {}", numbers.count, names.count);
}
