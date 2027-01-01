//! A fault of the runtime's heap. The test fails until it is fixed, and has a program of its own, since what another
//! test takes from the heap moves the pieces it waits for.

// The heap is this program's allocator once it links the runtime.
use sharp_runtime as _;

/// A chunk whose free pieces a look counted keeps the count where its one piece left over makes no list, so the next
/// look takes the chunk for empty while pieces of it are in use, and gives their memory to others.
#[test]
fn no_memory_is_given_twice() {
    let mut state = 88_172_645_463_325_252u64;
    let mut next = |bound: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;

        (state % bound as u64) as usize
    };
    let mut held: Vec<(Vec<u8>, u8)> = Vec::new();
    for turn in 0..3000usize {
        let size = [15872, 9000, 12000, 6000, 20000][next(5)];
        for at in 0..100 {
            let byte = (turn as u8).wrapping_mul(31).wrapping_add(at);
            held.push((vec![byte; size], byte));
        }
        let left = next(60);
        while held.len() > left {
            let (bytes, byte) = held.swap_remove(next(held.len()));
            assert!(bytes.iter().all(|held| *held == byte), "turn {turn}: {} bytes hold another's", bytes.len());
        }
    }
}
