use std::cmp::Reverse;
use std::collections::BinaryHeap;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Work {
    Arrives(i64),
    Finishes(usize, i64),
    #[allow(dead_code)]
    Breaks(usize),
    Repaired(usize),
}

struct Machine {
    speed: i64,
    part: Option<i64>,
    is_broken: bool,
    done: i64,
}

impl Machine {
    fn is_free(&self) -> bool {
        self.part.is_none() && !self.is_broken
    }
}

struct Factory {
    machines: Vec<Machine>,
    events: BinaryHeap<Reverse<((i64, i64), Work)>>,
    waiting: Vec<i64>,
    next: usize,
    made: i64,
    seed: i64,
    longest: usize,
    now: i64,
}

impl Factory {
    fn random(&mut self, below: i64) -> i64 {
        self.seed = self.seed * 16807 % 2147483647;
        self.seed % below
    }

    fn plan(&mut self, time: i64, work: Work) {
        self.events.push(Reverse(((self.now + time, self.made), work)));
        self.made += 1;
    }

    fn run(&mut self, parts: i64) {
        self.plan(0, Work::Arrives(0));
        while let Some(Reverse((_, work))) = self.events.pop() {
            self.handle(work, parts);
        }
    }

    fn handle(&mut self, work: Work, parts: i64) {
        match work {
            Work::Arrives(part) => {
                self.now += self.random(3);
                self.waiting.push(part);
                if part + 1 < parts {
                    let time = self.random(4);
                    self.plan(time, Work::Arrives(part + 1));
                }
            }
            Work::Finishes(machine, _) => {
                self.machines[machine].part = None;
                self.machines[machine].done += 1;
                if self.random(50) == 0 {
                    self.machines[machine].is_broken = true;
                    let time = self.random(40) + 1;
                    self.plan(time, Work::Repaired(machine));
                }
            }
            Work::Breaks(machine) => self.machines[machine].is_broken = true,
            Work::Repaired(machine) => self.machines[machine].is_broken = false,
        }
        self.start();
    }

    fn start(&mut self) {
        for index in 0..self.machines.len() {
            if self.next >= self.waiting.len() {
                break;
            }
            if self.machines[index].is_free() {
                let part = self.waiting[self.next];
                self.next += 1;
                self.machines[index].part = Some(part);
                let speed = self.machines[index].speed;
                let time = self.random(speed) + 1;
                self.plan(time, Work::Finishes(index, part));
            }
        }
        self.longest = self.longest.max(self.waiting.len() - self.next);
    }
}

fn main() {
    let machines =
        [4, 9, 14, 20, 30].map(|speed| Machine { speed, part: None, is_broken: false, done: 0 }).into_iter().collect();
    let mut factory = Factory {
        machines,
        events: BinaryHeap::new(),
        waiting: Vec::new(),
        next: 0,
        made: 0,
        seed: 7,
        longest: 0,
        now: 0,
    };
    factory.run(100000);
    let done: Vec<String> = factory.machines.iter().map(|machine| machine.done.to_string()).collect();
    println!("{}", done.join(" "));
    println!("{} waited at most, over at {}", factory.longest, factory.now);
}
