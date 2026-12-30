enum Step {
    Push(i64),
    Load(usize),
    Store(usize),
    Add,
    Multiply,
    Remainder(i64),
    JumpIfLess(i64, usize),
    Halt,
}

fn run(steps: &[Step]) -> i64 {
    let mut stack: Vec<i64> = Vec::new();
    let mut slots = [0i64; 2];
    let mut next = 0;
    loop {
        let step = &steps[next];
        next += 1;
        match step {
            Step::Push(value) => stack.push(*value),
            Step::Load(slot) => stack.push(slots[*slot]),
            Step::Store(slot) => slots[*slot] = stack.pop().unwrap(),
            Step::Add => {
                let (one, two) = (stack.pop().unwrap(), stack.pop().unwrap());
                stack.push(one + two);
            }
            Step::Multiply => {
                let (one, two) = (stack.pop().unwrap(), stack.pop().unwrap());
                stack.push(one * two);
            }
            Step::Remainder(by) => {
                let one = stack.pop().unwrap();
                stack.push(one % by);
            }
            Step::JumpIfLess(bound, target) => {
                if stack.pop().unwrap() < *bound {
                    next = *target;
                }
            }
            Step::Halt => return slots[1],
        }
    }
}

fn main() {
    let steps = vec![
        Step::Push(0),
        Step::Store(0),
        Step::Push(1),
        Step::Store(1),
        Step::Load(1),
        Step::Push(31),
        Step::Multiply,
        Step::Load(0),
        Step::Add,
        Step::Remainder(1_000_003),
        Step::Store(1),
        Step::Load(0),
        Step::Push(1),
        Step::Add,
        Step::Store(0),
        Step::Load(0),
        Step::JumpIfLess(1_000_000, 4),
        Step::Halt,
    ];
    println!("{}", run(&steps));
}
