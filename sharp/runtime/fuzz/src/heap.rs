//! Random pieces, pages and mappings of the runtime's heap, which each keep the byte they are filled with until they are
//! given back, on one thread or several that give back what others took. `heap <seed> <seconds> [<threads>] [<most bytes>]`

use std::alloc::Layout;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use sharp_runtime::memory::memory_get_usage;

struct Chance(u64);

impl Chance {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;

        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16) % bound.max(1) as u64) as usize
    }
}

unsafe extern "C" {
    safe fn sharp_allocate(size: usize) -> *mut u8;
    fn sharp_free(object: *mut u8, size: usize);
}

struct Piece {
    memory: *mut u8,
    /// Whether it is an object of compiled code, which names its size and nothing else.
    object: bool,
    layout: Layout,
    byte: u8,
}

// SAFETY: a piece has one owner.
unsafe impl Send for Piece {}

impl Piece {
    fn new(size: usize, align: usize, zeroed: bool, byte: u8) -> Self {
        let layout = Layout::from_size_align(size, align).expect("a layout");
        // SAFETY: the layout is of some bytes.
        let memory = unsafe { if zeroed { std::alloc::alloc_zeroed(layout) } else { std::alloc::alloc(layout) } };
        assert!(!memory.is_null() && memory.addr() % align == 0, "{layout:?} at {memory:?}");
        let mut piece = Self { memory, object: false, layout, byte: 0 };
        assert!(!zeroed || piece.holds(size), "zeros of {layout:?}");
        piece.fill(byte);

        piece
    }

    fn object(size: usize, byte: u8) -> Self {
        let layout = Layout::from_size_align(size, 8).expect("a layout");
        let mut piece = Self { memory: sharp_allocate(size), object: true, layout, byte };
        piece.fill(byte);

        piece
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: the piece is this one's.
        unsafe { std::slice::from_raw_parts_mut(self.memory, self.layout.size()) }
    }

    fn fill(&mut self, byte: u8) {
        self.byte = byte;
        self.bytes().fill(byte);
    }

    fn holds(&mut self, count: usize) -> bool {
        let byte = self.byte;

        self.bytes()[..count].iter().all(|held| *held == byte)
    }

    fn grow(&mut self, size: usize) {
        assert!(
            self.holds(self.layout.size()),
            "{:?} at {:?} holds another byte than {}",
            self.layout,
            self.memory,
            self.byte
        );
        // SAFETY: the piece is this one's, and the size is some bytes.
        self.memory = unsafe { std::alloc::realloc(self.memory, self.layout, size) };
        let kept = self.layout.size().min(size);
        self.layout = Layout::from_size_align(size, self.layout.align()).expect("a layout");
        assert!(self.holds(kept), "{:?} grew and lost its bytes", self.layout);
        let byte = self.byte.wrapping_add(1);
        self.fill(byte);
    }
}

impl Drop for Piece {
    fn drop(&mut self) {
        let layout = self.layout;
        assert!(self.holds(layout.size()), "{layout:?} at {:?} holds another byte than {}", self.memory, self.byte);
        // SAFETY: nothing reads the piece after this.
        unsafe {
            if self.object {
                sharp_free(self.memory, layout.size());
            } else {
                std::alloc::dealloc(self.memory, layout);
            }
        }
    }
}

fn size(chance: &mut Chance, most: usize) -> usize {
    let size = match chance.below(20) {
        0 => chance.below(3_000_000),
        1 | 2 => chance.below(600_000),
        3..=5 => chance.below(40_000),
        6..=9 => chance.below(5_000),
        _ => chance.below(300),
    };

    size.min(most - 1) + 1
}

fn turn(chance: &mut Chance, held: &mut Vec<Piece>, others: &Mutex<Vec<Piece>>, most: usize) {
    let byte = chance.below(255) as u8 + 1;
    match chance.below(12) {
        0..=4 => {
            let align = 1 << [3, 3, 3, 4, 4, 0, 6, 12, 14][chance.below(9)];
            held.push(Piece::new(size(chance, most), align, chance.below(4) == 0, byte));
        }
        // Many of one size come and go, as a program's objects do.
        5 => {
            let (size, count) = (size(chance, most.min(2000)), chance.below(2000));
            let object = chance.below(3) > 0;
            held.extend(
                (0..count).map(|_| if object { Piece::object(size, byte) } else { Piece::new(size, 8, false, byte) }),
            );
        }
        // Memory that grows step by step, as a text or a list does that is added to.
        6 if !held.is_empty() => {
            for _ in 0..chance.below(40) {
                let at = chance.below(held.len());
                let piece = &mut held[at];
                if !piece.object {
                    let size = if chance.below(3) == 0 {
                        size(chance, most)
                    } else {
                        (piece.layout.size() * 2).clamp(8, 6_000_000)
                    };
                    piece.grow(size);
                }
            }
        }
        7 => {
            let count = chance.below(held.len() + 1).min(3000);
            held.truncate(held.len() - count);
        }
        8 if !held.is_empty() => {
            let at = chance.below(held.len());
            let moved = held.split_off(at);
            others.lock().unwrap_or_else(|error| error.into_inner()).extend(moved);
        }
        9 => {
            let taken = std::mem::take(&mut *others.lock().unwrap_or_else(|error| error.into_inner()));
            drop(taken);
        }
        _ if !held.is_empty() => {
            let at = chance.below(held.len());
            drop(held.swap_remove(at));
        }
        _ => {}
    }
}

fn main() {
    let mut given = std::env::args().skip(1).map(|one| one.parse::<u64>().expect("a number"));
    let (first, seconds) = (given.next().unwrap_or(1), given.next().unwrap_or(10));
    let (threads, most) = (given.next().unwrap_or(1), given.next().unwrap_or(u64::MAX) as usize);
    let started = Instant::now();
    let mut seed = first;
    while started.elapsed() < Duration::from_secs(seconds) {
        let others = Mutex::new(Vec::new());
        let others = &others;
        let run = move |seed: u64| {
            let mut chance = Chance(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let mut held = Vec::new();
            for _ in 0..600 {
                turn(&mut chance, &mut held, &others, most);
            }
        };
        if threads == 1 {
            run(seed);
        } else {
            std::thread::scope(|scope| (0..threads).for_each(|index| drop(scope.spawn(move || run(seed + index)))));
        }
        seed += threads;
    }
    println!("heap: seeds {first} to {seed} on {threads} threads, {} bytes held at the end", memory_get_usage());
}
