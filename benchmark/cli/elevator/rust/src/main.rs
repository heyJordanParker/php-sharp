#[derive(Clone)]
struct Rider {
    to: usize,
    since: usize,
}

trait Chooser {
    fn next(&mut self, floor: usize, riders: &[Rider], waiting: &[Vec<Rider>]) -> usize;
}

struct Nearest;

impl Chooser for Nearest {
    fn next(&mut self, at: usize, riders: &[Rider], waiting: &[Vec<Rider>]) -> usize {
        let (mut best, mut least) = (at, 1000);
        for floor in 0..waiting.len() {
            let wanted = !waiting[floor].is_empty() || riders.iter().any(|rider| rider.to == floor);
            let distance = floor.abs_diff(at);
            if wanted && distance < least && distance > 0 {
                best = floor;
                least = distance;
            }
        }
        best
    }
}

struct Sweep {
    up: bool,
}

impl Chooser for Sweep {
    fn next(&mut self, at: usize, _: &[Rider], waiting: &[Vec<Rider>]) -> usize {
        if at == waiting.len() - 1 {
            self.up = false;
        } else if at == 0 {
            self.up = true;
        }
        if self.up { at + 1 } else { at - 1 }
    }
}

struct Car {
    floor: usize,
    riders: Vec<Rider>,
    chooser: Box<dyn Chooser>,
    room: usize,
}

impl Car {
    fn moved(&mut self, waiting: &[Vec<Rider>]) -> usize {
        let next = self.chooser.next(self.floor, &self.riders, waiting);
        let distance = next.abs_diff(self.floor);
        self.floor = next;
        distance
    }
}

struct Building {
    car: Car,
    floors: usize,
    waiting: Vec<Vec<Rider>>,
    seed: usize,
    time: usize,
    waited: usize,
    carried: usize,
}

impl Building {
    fn new(car: Car, floors: usize) -> Self {
        Self { car, floors, waiting: vec![Vec::new(); floors], seed: 31, time: 0, waited: 0, carried: 0 }
    }

    fn drawn(&mut self, most: usize) -> usize {
        self.seed = self.seed * 16807 % 2147483647;
        self.seed % most
    }

    fn arrive(&mut self) {
        let from = self.drawn(self.floors);
        let to = self.drawn(self.floors);
        if from != to {
            self.waiting[from].push(Rider { to, since: self.time });
        }
    }

    fn open(&mut self) {
        let floor = self.car.floor;
        let (leaving, mut riders): (Vec<Rider>, Vec<Rider>) =
            self.car.riders.drain(..).partition(|rider| rider.to == floor);
        for rider in leaving {
            self.waited += self.time - rider.since;
            self.carried += 1;
        }
        let mut left = Vec::new();
        for rider in self.waiting[floor].drain(..) {
            if riders.len() < self.car.room {
                riders.push(rider);
            } else {
                left.push(rider);
            }
        }
        self.waiting[floor] = left;
        self.car.riders = riders;
    }

    fn run(&mut self, steps: usize) -> String {
        for _ in 0..steps {
            if self.drawn(3) == 0 {
                self.arrive();
            }
            self.time += self.car.moved(&self.waiting) + 1;
            self.open();
        }
        format!("{} carried in {}, {} each", self.carried, self.time, self.waited / self.carried)
    }
}

fn main() {
    let choosers: Vec<(&str, Box<dyn Chooser>)> =
        vec![("nearest", Box::new(Nearest)), ("sweep", Box::new(Sweep { up: true }))];
    for (name, chooser) in choosers {
        let car = Car { floor: 0, riders: Vec::new(), chooser, room: 6 };
        println!("{name}: {}", Building::new(car, 12).run(60000));
    }
}
