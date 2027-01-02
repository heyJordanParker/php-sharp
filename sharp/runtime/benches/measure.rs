// A benchmark prints its times, which are floats.
#![allow(clippy::float_arithmetic, clippy::print_stdout)]

use std::hint::black_box;
use std::sync::LazyLock;

/// The rows to time, as `name/size` apart by spaces, or every row when it is not set.
static ROWS: LazyLock<Option<String>> = LazyLock::new(|| std::env::var("SPEED_ROWS").ok());

/// The CPU time this process has used, in nanoseconds.
fn cpu() -> u64 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `time` is a timespec the call writes.
    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &raw mut time) };

    time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64
}

/// The part of the rows this process times and the number of parts, from `SHARP_PART` as `part/parts`, so the parts run
/// side by side. A row is in the part its name's CRC-32 picks, which `benchmark/natives.php` picks too.
pub fn part() -> (u32, u32) {
    let given = std::env::var("SHARP_PART").ok();

    given
        .and_then(|given| {
            let (part, parts) = given.split_once('/')?;

            Some((part.parse().ok()?, parts.parse().ok()?))
        })
        .unwrap_or((0, 1))
}

/// The calls one run of a case under a few nanoseconds makes, so the loop around it counts for none of its time.
pub const BATCH: u32 = 1000;

/// Prints the case's CPU time per call, the least of five rounds of 20 ms, and the CRC-32 of what it answers.
pub fn case<T>(name: &str, size: &str, answer: Option<&[u8]>, call: impl FnMut() -> T) {
    timed(name, size, answer, 1, call);
}

/// As [`case`] times `call`, but [`BATCH`] calls a run, and prints the time of one.
pub fn batch<T>(name: &str, size: &str, answer: &[u8], mut call: impl FnMut() -> T) {
    timed(name, size, Some(answer), BATCH, || {
        for _ in 0..BATCH {
            black_box(call());
        }
    });
}

/// Prints the CPU time of one of the `per` calls `call` makes.
fn timed<T>(name: &str, size: &str, answer: Option<&[u8]>, per: u32, mut call: impl FnMut() -> T) {
    if ROWS.as_deref().is_some_and(|rows| !rows.split(' ').any(|row| row.split_once('/') == Some((name, size)))) {
        return;
    }
    // `SHARP_BENCH` times the rows of one name alone, for a profile.
    if std::env::var("SHARP_BENCH").is_ok_and(|wanted| wanted != name) {
        return;
    }
    let (part, parts) = part();
    if crc32fast::hash(name.as_bytes()) % parts != part {
        return;
    }
    let mut calls = 1u64;
    let mut best = f64::MAX;
    let mut round = 0;
    while round < 6 {
        let start = cpu();
        for _ in 0..calls {
            black_box(call());
        }
        let spent = cpu() - start;
        if round == 0 && spent < 20_000_000 {
            calls *= 2;
            continue;
        }
        if round > 0 {
            best = best.min(spent as f64 / calls as f64);
        }
        round += 1;
    }
    let answer = answer.map_or_else(|| "-".to_owned(), |answer| crc32fast::hash(answer).to_string());
    println!("{name}\t{size}\t{:.2}\t{answer}", best / f64::from(per));
}

pub const SHORT: &[u8] = b"Hello, PHP# world!";

pub fn long() -> Vec<u8> {
    let mut long = SHORT.repeat(227);
    long.extend_from_slice(b" END42");

    long
}

pub fn joined<T>(parts: &[T]) -> Vec<u8>
where
    T: AsRef<[u8]>,
{
    parts.iter().map(|part| part.as_ref().to_vec()).collect::<Vec<_>>().join(&0)
}

pub fn flag(value: bool) -> &'static [u8] {
    if value { b"1" } else { b"0" }
}
