use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Up,
    Down,
    Still,
}

struct Elevator {
    floor: i64,
    way: Way,
    served: i64,
    calls: VecDeque<i64>,
}

impl Elevator {
    fn cost(&self, floor: i64) -> i64 {
        let from = self.calls.back().copied().unwrap_or(self.floor);
        (from - floor).abs() + self.calls.len() as i64 * 3
    }

    fn step(&mut self) -> i64 {
        let Some(&to) = self.calls.front() else {
            self.way = Way::Still;
            return 0;
        };
        if to == self.floor {
            self.calls.pop_front();
            self.served += 1;
            return 0;
        }
        self.way = if to > self.floor { Way::Up } else { Way::Down };
        self.floor += match self.way {
            Way::Up => 1,
            Way::Down => -1,
            Way::Still => 0,
        };
        1
    }
}

fn main() {
    let mut elevators: Vec<Elevator> =
        (0..6).map(|at| Elevator { floor: at * 5, way: Way::Still, served: 0, calls: VecDeque::new() }).collect();
    let (mut x, mut moved) = (11i64, 0);
    for _ in 0..30000 {
        x = x * 48271 % 2147483647;
        if x % 4 == 0 {
            let floor = x / 7 % 40;
            let mut best = 0;
            for (at, elevator) in elevators.iter().enumerate() {
                if elevator.cost(floor) < elevators[best].cost(floor) {
                    best = at;
                }
            }
            elevators[best].calls.push_back(floor);
        }
        for elevator in &mut elevators {
            moved += elevator.step();
        }
    }
    let served: Vec<String> = elevators.iter().map(|elevator| elevator.served.to_string()).collect();
    println!("{} {}", moved, served.join(","));
}
