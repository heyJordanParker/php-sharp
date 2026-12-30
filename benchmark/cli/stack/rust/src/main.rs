struct Stack<T> {
    held: Vec<T>,
}

impl<T> Stack<T> {
    fn push(&mut self, value: T) {
        self.held.push(value);
    }

    fn pop(&mut self) -> T {
        self.held.pop().unwrap()
    }

    fn is_empty(&self) -> bool {
        self.held.is_empty()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Op {
    Push,
    Add,
    Multiply,
    Subtract,
}

fn main() {
    let mut program = Vec::new();
    for i in 0..1000 {
        program.push(Op::Push);
        program.push(Op::Push);
        program.push([Op::Add, Op::Multiply, Op::Subtract][i % 3]);
        program.push(Op::Add);
    }
    let mut total = 0i64;
    for round in 0..3000i64 {
        let mut stack = Stack { held: Vec::new() };
        stack.push(round);
        let mut next = 1;
        for &op in &program {
            if op == Op::Push {
                stack.push(next);
                next = next * 31 % 1009;
                continue;
            }
            let right = stack.pop();
            let left = stack.pop();
            stack.push(match op {
                Op::Add => (left + right) % 1_000_003,
                Op::Multiply => left * right % 1_000_003,
                Op::Subtract => left - right,
                Op::Push => 0,
            });
        }
        while !stack.is_empty() {
            total += stack.pop();
        }
    }
    println!("{total}");
}
