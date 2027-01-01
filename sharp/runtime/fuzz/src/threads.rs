//! What threads share. `threads memory <rounds> <threads>` starts threads that take memory of a few sizes, give all of it
//! back and end, as those of a `parallel()` do, so what the heap holds after many of them is what each left behind.
//! `threads owners <seconds> <threads>` has them enter `synchronized` objects in any order, one within another, and
//! change statics, which no other thread may see half done.

use std::cell::UnsafeCell;
use std::mem::ManuallyDrop;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use sharp_runtime::memory::memory_get_usage;
use sharp_runtime::owners;
use sharp_runtime::parallel;
use sharp_runtime::value::Text;

fn memory(rounds: usize, threads: usize) {
    for round in 0..=rounds {
        let run = |index: usize| {
            let held: Vec<Vec<u8>> = (0..40).map(|at| vec![index as u8; 20 + at * 90]).collect();
            drop(held);
        };
        // SAFETY: each call holds only values of its own.
        unsafe { parallel::each(threads * 4, threads, Duration::ZERO, &run) };
        if round % (rounds / 5).max(1) == 0 {
            println!("after {round} rounds of {threads} threads: {} bytes held", memory_get_usage());
        }
    }
}

/// An object that one chain at a time changes. Both of its counts are always the same where nothing tears.
#[repr(align(16))]
struct Owned([UnsafeCell<u64>; 2]);

// SAFETY: whoever reads or writes one holds it, which is what this checks.
unsafe impl Sync for Owned {}

impl Owned {
    fn new() -> Self {
        Self([UnsafeCell::new(0), UnsafeCell::new(0)])
    }

    fn start(&self) -> *const u8 {
        std::ptr::from_ref(self).cast()
    }

    fn read(&self) -> u64 {
        // SAFETY: the caller holds the object.
        let [one, two] = [0, 1].map(|at| unsafe { self.0[at].get().read_volatile() });
        assert_eq!(one, two, "a thread sees what another has half done");

        one
    }

    fn add(&self) {
        let next = self.read() + 1;
        // SAFETY: as above.
        self.0.iter().for_each(|held| unsafe { held.get().write_volatile(next) });
    }
}

fn shared(seconds: u64, threads: usize) {
    let objects: Vec<Owned> = (0..5).map(|_| Owned::new()).collect();
    let statics: Vec<Owned> = (0..3).map(|_| Owned::new()).collect();
    let [entered, changed, deadlocks, turns] = [const { AtomicUsize::new(0) }; 4];
    let over = AtomicBool::new(false);
    let work = |seed: usize| {
        let name = Text::of(b"Shop.sell");
        let mut state = (seed as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut below = |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;

            (state >> 20) as usize % bound
        };
        while !over.load(Ordering::Relaxed) {
            let mut held = Vec::new();
            for _ in 0..=below(4) {
                let object = &objects[below(objects.len())];
                // SAFETY: the call keeps no holder of the name.
                let name = ManuallyDrop::new(unsafe { std::ptr::read(&name) });
                match owners::sharp_synchronized_lock(object.start(), name) {
                    0 => {
                        object.add();
                        entered.fetch_add(1, Ordering::Relaxed);
                        held.push(object);
                    }
                    2 => {
                        deadlocks.fetch_add(1, Ordering::Relaxed);
                        break;
                    }
                    other => panic!("a chain of its own enters with {other}"),
                }
            }
            while let Some(object) = held.pop() {
                object.read();
                owners::sharp_synchronized_leave(object.start());
            }
            let class = &statics[below(statics.len())];
            if below(3) == 0 {
                owners::sharp_statics_write(class.start());
                owners::sharp_statics_write(class.start());
                class.add();
                owners::sharp_statics_write_end(class.start());
                class.read();
                owners::sharp_statics_write_end(class.start());
                changed.fetch_add(1, Ordering::Relaxed);
            } else {
                owners::sharp_statics_read(class.start());
                class.read();
                owners::sharp_statics_read_end(class.start());
            }
            turns.fetch_add(1, Ordering::Relaxed);
        }
    };
    let started = Instant::now();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads).map(|seed| scope.spawn(move || work(seed))).collect();
        let (mut before, mut since) = (0, Instant::now());
        while started.elapsed() < Duration::from_secs(seconds) {
            std::thread::park_timeout(Duration::from_millis(50));
            let now = turns.load(Ordering::Relaxed);
            if now != before {
                (before, since) = (now, Instant::now());
            } else if since.elapsed() > Duration::from_secs(5) {
                println!("threads owners: no thread goes on after {now} turns");
                std::process::exit(1);
            }
        }
        over.store(true, Ordering::Relaxed);
        workers.into_iter().for_each(|worker| worker.join().expect("a thread ends"));
    });
    let counted = |of: &[Owned]| of.iter().map(Owned::read).sum::<u64>();
    assert_eq!(counted(&objects), entered.load(Ordering::Relaxed) as u64, "each entry counts");
    assert_eq!(counted(&statics), changed.load(Ordering::Relaxed) as u64, "each change counts");
    println!(
        "threads owners: {entered:?} entries, {deadlocks:?} deadlocks refused, {changed:?} changes of statics on {threads} threads"
    );
}

fn main() {
    let given: Vec<String> = std::env::args().skip(1).collect();
    let number = |at: usize, or: usize| given.get(at).map_or(or, |one| one.parse().expect("a number"));
    match given.first().map(String::as_str) {
        Some("memory") => memory(number(1, 2000), number(2, 4)),
        Some("owners") => shared(number(1, 10) as u64, number(2, 4)),
        _ => eprintln!("threads memory <rounds> <threads>, or threads owners <seconds> <threads>"),
    }
}
