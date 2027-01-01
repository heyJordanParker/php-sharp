enum Step {
    Push(i64),
    Load(usize),
    Store(usize),
    Add,
    Multiply,
    Remainder,
    Less,
    JumpUnless(usize),
    Jump(usize),
    Halt,
}

struct Machine {
    stack: Vec<i64>,
    slots: Vec<i64>,
}

impl Machine {
    fn run(&mut self, steps: &[Step]) -> i64 {
        let mut at = 0;
        loop {
            let step = &steps[at];
            at += 1;
            match step {
                Step::Push(value) => self.stack.push(*value),
                Step::Load(slot) => self.stack.push(self.slots[*slot]),
                Step::Store(slot) => self.slots[*slot] = self.stack.pop().unwrap(),
                Step::Add => {
                    let right = self.stack.pop().unwrap();
                    let left = self.stack.pop().unwrap();
                    self.stack.push(left + right);
                }
                Step::Multiply => {
                    let right = self.stack.pop().unwrap();
                    let left = self.stack.pop().unwrap();
                    self.stack.push(left * right);
                }
                Step::Remainder => {
                    let right = self.stack.pop().unwrap();
                    let left = self.stack.pop().unwrap();
                    self.stack.push(left % right);
                }
                Step::Less => {
                    let right = self.stack.pop().unwrap();
                    let left = self.stack.pop().unwrap();
                    self.stack.push(i64::from(left < right));
                }
                Step::JumpUnless(to) => {
                    if self.stack.pop().unwrap() == 0 {
                        at = *to;
                    }
                }
                Step::Jump(to) => at = *to,
                Step::Halt => return self.slots[1],
            }
        }
    }
}

fn main() {
    let steps = vec![
        Step::Load(0),
        Step::Push(3000000),
        Step::Less,
        Step::JumpUnless(16),
        Step::Load(1),
        Step::Push(31),
        Step::Multiply,
        Step::Load(0),
        Step::Add,
        Step::Push(1000003),
        Step::Remainder,
        Step::Store(1),
        Step::Load(0),
        Step::Push(1),
        Step::Add,
        Step::Jump(17),
        Step::Halt,
        Step::Store(0),
        Step::Jump(0),
    ];
    let mut machine = Machine { stack: Vec::new(), slots: vec![0, 0, 0, 0] };
    println!("{}", machine.run(&steps));
}
