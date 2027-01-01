struct Heap<T, F: Fn(&T, &T) -> bool> {
    items: Vec<T>,
    is_before: F,
}

impl<T, F: Fn(&T, &T) -> bool> Heap<T, F> {
    fn new(is_before: F) -> Self {
        Heap { items: Vec::new(), is_before }
    }

    fn push(&mut self, item: T) {
        self.items.push(item);
        let mut at = self.items.len() - 1;
        while at > 0 {
            let parent = (at - 1) / 2;
            if !(self.is_before)(&self.items[at], &self.items[parent]) {
                break;
            }
            self.items.swap(at, parent);
            at = parent;
        }
    }

    fn pop(&mut self) -> T {
        let last = self.items.len() - 1;
        self.items.swap(0, last);
        let top = self.items.pop().unwrap();
        let mut at = 0;
        loop {
            let mut least = at;
            for child in [2 * at + 1, 2 * at + 2] {
                if child < self.items.len() && (self.is_before)(&self.items[child], &self.items[least]) {
                    least = child;
                }
            }
            if least == at {
                return top;
            }
            self.items.swap(at, least);
            at = least;
        }
    }
}

struct Job {
    name: String,
    priority: i64,
    due: i64,
}

fn main() {
    let mut jobs = Heap::new(|one: &Job, other: &Job| {
        one.priority > other.priority || one.priority == other.priority && one.due < other.due
    });
    let mut seed = 91i64;
    let mut late = 0;
    let mut last = String::new();
    for time in 0..60000 {
        seed = seed * 16807 % 2147483647;
        jobs.push(Job { name: format!("job {time}"), priority: seed % 10, due: time + seed / 128 % 500 });
        if time % 3 == 2 {
            let job = jobs.pop();
            if job.due < time {
                late += 1;
            }
            last = job.name;
        }
    }
    println!("{} left, {late} late, {last}", jobs.items.len());
    let mut numbers = Heap::new(|one: &i64, other: &i64| one < other);
    for _ in 0..100000 {
        seed = seed * 16807 % 2147483647;
        numbers.push(seed);
    }
    let mut sum = 0;
    for _ in 0..50000 {
        sum = (sum * 31 + numbers.pop()) % 1000003;
    }
    println!("{sum} {}", numbers.pop());
}
