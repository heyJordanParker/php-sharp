struct Job {
    id: i64,
    due: i64,
}

impl Job {
    fn is_before(&self, other: &Job) -> bool {
        self.due < other.due || self.due == other.due && self.id < other.id
    }
}

struct Heap {
    jobs: Vec<Box<Job>>,
}

impl Heap {
    fn add(&mut self, job: Box<Job>) {
        self.jobs.push(job);
        let mut at = self.jobs.len() - 1;
        while at > 0 {
            let above = (at - 1) / 2;
            if !self.jobs[at].is_before(&self.jobs[above]) {
                break;
            }
            self.jobs.swap(at, above);
            at = above;
        }
    }

    fn take(&mut self) -> Box<Job> {
        let first = self.jobs.swap_remove(0);
        let mut at = 0;
        loop {
            let (left, right) = (at * 2 + 1, at * 2 + 2);
            let mut least = at;
            if left < self.jobs.len() && self.jobs[left].is_before(&self.jobs[least]) {
                least = left;
            }
            if right < self.jobs.len() && self.jobs[right].is_before(&self.jobs[least]) {
                least = right;
            }
            if least == at {
                return first;
            }
            self.jobs.swap(at, least);
            at = least;
        }
    }
}

fn main() {
    let mut heap = Heap { jobs: Vec::new() };
    let (mut x, mut sum, mut time) = (99i64, 0i64, 0i64);
    for id in 0..2000 {
        x = x * 48271 % 2147483647;
        heap.add(Box::new(Job { id, due: x % 10000 }));
    }
    for _ in 0..100000 {
        let job = heap.take();
        time = job.due;
        sum = (sum * 31 + job.id) % 1000003;
        x = x * 48271 % 2147483647;
        heap.add(Box::new(Job { id: job.id, due: time + x % 500 + 1 }));
    }
    println!("{time} {sum} {}", heap.jobs.len());
}
