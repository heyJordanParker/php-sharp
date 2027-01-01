struct Stack<T> {
    held: Vec<T>,
}

impl<T> Stack<T> {
    fn new() -> Self {
        Stack { held: Vec::new() }
    }

    fn push(&mut self, value: T) {
        self.held.push(value);
    }

    fn pop(&mut self) -> T {
        self.held.pop().expect("nothing is held")
    }

    fn size(&self) -> usize {
        self.held.len()
    }
}

fn main() {
    let mut numbers: Stack<i64> = Stack::new();
    let mut names: Stack<String> = Stack::new();
    let mut x = 3i64;
    let mut sum = 0;
    for i in 0..200000 {
        x = x * 48271 % 2147483647;
        if x % 3 != 0 || numbers.size() == 0 {
            numbers.push(x % 1000);
            if i % 8 == 0 {
                names.push(format!("n{}", x % 100));
            }
        } else {
            sum = (sum + numbers.pop() * 7) % 1000003;
            if names.size() > 3 {
                sum += names.pop().len() as i64;
            }
        }
    }
    println!("{sum} {} {} {}", numbers.size(), names.size(), names.pop());
}
