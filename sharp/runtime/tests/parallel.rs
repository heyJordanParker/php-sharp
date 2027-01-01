use std::ffi::c_void;
use std::sync::Barrier;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;

use sharp_runtime::parallel;
use sharp_runtime::throw::sharp_raise;
use sharp_runtime::throw::sharp_thrown;
use sharp_runtime::value::List;
use sharp_runtime::value::Text;
use sharp_runtime::value::sharp_text_int;
use sharp_runtime::value::sharp_text_join;

const ITEMS: usize = 20_000;

fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from).max(4)
}

#[test]
fn every_core_holds_and_lets_go_of_the_objects_a_list_shares() {
    let shared = Text::new(b"shared".to_vec());
    let items = List::new(vec![shared.clone(); ITEMS]);
    let lengths: Vec<AtomicUsize> = std::iter::repeat_with(|| AtomicUsize::new(0)).take(ITEMS).collect();

    let item = |index: usize| {
        let held = items.clone();
        let item = held[index].clone();
        let part = item.view(0..index % 7);
        lengths[index].store(part.len() + shared.clone().len(), Ordering::Relaxed);
    };
    // SAFETY: each call reads what they share, and writes only its own length.
    unsafe { parallel::each(ITEMS, cores(), Duration::ZERO, &item) };

    assert!(lengths.iter().enumerate().all(|(index, length)| length.load(Ordering::Relaxed) == index % 7 + 6));
    assert_eq!((items.holders(), shared.holders()), (1, 1 + i64::try_from(ITEMS).unwrap_or(0)));
}

#[test]
fn every_core_appends_to_one_text_and_gets_a_text_of_its_own() {
    let joined = |parts: [Text; 2]| {
        // SAFETY: the array holds its two texts.
        unsafe { sharp_text_join(parts.as_ptr(), parts.len()) }
    };
    let start = joined([Text::new(vec![b'x'; 300]), Text::new(b"-".to_vec())]);
    let wrong = AtomicUsize::new(0);

    let item = |index: usize| {
        let end = sharp_text_int(index as i64);
        let grown = joined([start.clone(), end.clone()]);
        let longer = joined([grown.clone(), end.clone()]);
        let right = grown[..301] == start[..] && grown[301..] == end[..];
        let right = right && longer[..grown.len()] == grown[..] && longer[grown.len()..] == end[..];
        wrong.fetch_add(usize::from(!right), Ordering::Relaxed);
    };
    // SAFETY: each call reads the text they share, and writes only texts of its own.
    unsafe { parallel::each(ITEMS, cores(), Duration::ZERO, &item) };

    assert_eq!((wrong.load(Ordering::Relaxed), start.holders()), (0, 1));
}

#[test]
fn the_first_item_that_throws_is_what_the_caller_catches() {
    let thrown: Vec<Text> = (0..ITEMS).map(|index| Text::new(index.to_string().into_bytes())).collect();

    let item = |index: usize| {
        if index % 1000 == 999 {
            // SAFETY: a `string` is one pointer to its counted object, whose holder goes with it.
            sharp_raise(unsafe { std::mem::transmute::<Text, *const c_void>(thrown[index].clone()) });
        }
    };
    // SAFETY: each call raises a holder of a `string` of its own.
    unsafe { parallel::each(ITEMS, cores(), Duration::ZERO, &item) };

    let caught = sharp_thrown();
    assert!(!caught.is_null());
    // SAFETY: what was raised is a `string`, with its holder.
    let caught = unsafe { std::mem::transmute::<*const c_void, Text>(caught) };
    assert_eq!(&*caught, b"999");
    let held: Vec<i64> = thrown.iter().map(Text::holders).collect();
    assert_eq!(held.iter().sum::<i64>(), i64::try_from(ITEMS).unwrap_or(0) + 1);
}

#[test]
fn a_run_that_ends_leaves_another_that_overlaps_it_counted() {
    let started = Barrier::new(2);
    let ended = Barrier::new(2);
    let run = |first: bool| {
        let shared = Text::new(b"shared".to_vec());
        let item = |index: usize| {
            if index == 0 {
                started.wait();
                if !first {
                    ended.wait();
                }
            }
            drop(shared.clone());
        };
        // SAFETY: each call holds the `string` they share and lets it go.
        unsafe { parallel::each(ITEMS, cores(), Duration::ZERO, &item) };
        if first {
            ended.wait();
        }
        assert_eq!(shared.holders(), 1);
    };

    std::thread::scope(|scope| {
        scope.spawn(|| run(true));
        run(false);
    });
}
