use std::cmp::Ordering;

use sharp_runtime::list::distinct_ints;
use sharp_runtime::list::distinct_texts;
use sharp_runtime::list::float_rank;
use sharp_runtime::list::has_text;
use sharp_runtime::list::int_rank;
use sharp_runtime::list::order_of;
use sharp_runtime::list::order_of_texts;
use sharp_runtime::value::List;
use sharp_runtime::value::Text;

/// Numbers that look random and are the same in each run.
fn scattered(count: usize, mask: u64) -> Vec<i64> {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;

        (state & mask).cast_signed()
    };

    std::iter::repeat_with(next).take(count).collect()
}

/// The lists each answer is compared over: none, few and many values, close together and far apart.
fn lists() -> Vec<Vec<i64>> {
    let mut lists = vec![vec![], vec![7], vec![i64::MAX, i64::MIN, 0, -1, 1, i64::MIN, i64::MAX], (0..600).collect()];
    for count in [2, 30, 255, 256, 700, 3000] {
        for mask in [0, 1, 0xFF, 0xFFFF, u64::MAX, 0xFF00_0000_0000_00FF] {
            lists.push(scattered(count, mask));
        }
    }

    lists
}

fn first_of_each<T>(values: &[T]) -> Vec<T>
where
    T: PartialEq + Clone,
{
    let mut kept: Vec<T> = Vec::new();
    for value in values {
        if !kept.contains(value) {
            kept.push(value.clone());
        }
    }

    kept
}

#[test]
fn each_value_is_kept_once_where_it_comes_first() {
    for list in lists() {
        assert_eq!(distinct_ints(&list), first_of_each(&list));
        let written: Vec<Vec<u8>> = list.iter().map(|value| value.to_string().into_bytes()).collect();
        let texts: Vec<Text> = written.iter().cloned().map(Text::new).collect();
        let kept: Vec<Vec<u8>> = distinct_texts(&texts).iter().map(|text| text.to_vec()).collect();
        assert_eq!(kept, first_of_each(&written));
    }
    assert!(distinct_texts(&[]).is_empty());
}

/// The places a stable sort of the keys gives.
fn stable<T>(keys: &[T], descending: bool, compare: impl Fn(&T, &T) -> Ordering) -> Vec<usize> {
    let mut places: Vec<usize> = (0..keys.len()).collect();
    places.sort_by(
        |&one, &two| {
            if descending { compare(&keys[two], &keys[one]) } else { compare(&keys[one], &keys[two]) }
        },
    );

    places
}

#[test]
fn keys_are_ordered_as_a_stable_sort_orders_them() {
    for list in lists() {
        let floats: Vec<f64> = list.iter().map(|&value| value as f64 / 8.0).chain([0.0, -0.0, f64::INFINITY]).collect();
        for descending in [false, true] {
            let unmoved = |keys: usize| (0..keys).collect::<Vec<_>>();
            let found = order_of(list.iter().map(|&key| int_rank(key)), descending);
            assert_eq!(found.unwrap_or_else(|| unmoved(list.len())), stable(&list, descending, Ord::cmp));
            let found = order_of(floats.iter().map(|&key| float_rank(key)), descending);
            let right = stable(&floats, descending, |one, two| one.partial_cmp(two).unwrap_or(Ordering::Equal));
            assert_eq!(found.unwrap_or_else(|| unmoved(floats.len())), right);
        }
    }
}

#[test]
fn a_key_that_is_no_number_is_after_each_that_is_one() {
    let keys = [f64::NAN, 1.0, f64::INFINITY, -f64::NAN, f64::NEG_INFINITY];
    assert_eq!(order_of(keys.iter().map(|&key| float_rank(key)), false), Some(vec![4, 1, 2, 0, 3]));
}

#[test]
fn texts_are_ordered_by_their_bytes_and_equal_ones_by_their_places() {
    let mut seed = 11usize;
    let mut next = |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);

        (seed >> 33) % below
    };
    let parts = ["", "a", "b", "\0", "\u{ff}", "abcdefgh", "customer ", "é"];
    for round in 0..400 {
        let start = parts[next(parts.len())].repeat(next(3));
        let mut key = || {
            let mut text = start.clone();
            for _ in 0..next(4) {
                text.push_str(parts[next(parts.len())]);
            }

            Text::new(text.into_bytes())
        };
        let keys: Vec<Text> = std::iter::repeat_with(&mut key).take([0, 1, 2, 9, 40, 700][round % 6]).collect();
        for descending in [false, true] {
            let mut expected: Vec<usize> = (0..keys.len()).collect();
            expected.sort_by(
                |&left, &right| {
                    if descending { keys[right].cmp(&keys[left]) } else { keys[left].cmp(&keys[right]) }
                },
            );
            let places = order_of_texts(&keys, descending);

            assert_eq!(places.is_none(), expected.is_sorted(), "it says whether a key moves");
            assert_eq!(places.unwrap_or_else(|| (0..keys.len()).collect()), expected);
        }
    }
}

#[test]
fn a_list_changes_at_each_end_and_inside_as_a_vec_does() {
    let mut state = 11usize;
    let mut next = |below: usize| {
        state = state.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E);

        (state >> 33) % below
    };
    for round in 0..60 {
        let mut expected: Vec<Text> = Vec::new();
        let mut list = List::new(Vec::new());
        // Each text that a list drops lets go of one holder.
        let held: Vec<Text> = (0..8).map(|at| Text::new(format!("held {at}").into_bytes())).collect();
        for _ in 0..700 {
            let text = held[next(held.len())].clone();
            let length = expected.len();
            // Some rounds grow, some lose about as many as they get, and some work at the front alone.
            let place = if round % 3 == 0 { 0 } else { next(length + 1) };
            match next(if round % 2 == 0 { 9 } else { 12 }) {
                0..=2 => {
                    list.insert(place, text.clone());
                    expected.insert(place, text);
                }
                3 | 4 => {
                    list.add(text.clone());
                    expected.push(text);
                }
                5 => {
                    let more: Vec<Text> = held[..next(held.len())].to_vec();
                    list.extend(&more);
                    expected.extend_from_slice(&more);
                }
                6 if length > 0 => {
                    let at = place.min(length - 1);
                    assert_eq!(*list.replace(at, text.clone()), *std::mem::replace(&mut expected[at], text));
                }
                7 => {
                    let other = list.clone();
                    list.add(text.clone());
                    assert_eq!(other.len(), length, "another holder of the list sees no change");
                    expected.push(text);
                }
                _ if length > 0 => {
                    let at = place.min(length - 1);
                    assert_eq!(*list.remove(at), *expected.remove(at));
                }
                _ => {
                    list.change(Vec::clear);
                    expected.clear();
                }
            }
            assert!(list.iter().map(|text| &**text).eq(expected.iter().map(|text| &**text)), "in round {round}");
        }
        drop(list);
        drop(expected);
        assert!(held.iter().all(|text| text.holders() == 1), "the list let go of each text");
    }
}

#[test]
fn a_queue_moves_few_elements() {
    let mut list = List::new((0..4).collect::<Vec<i64>>());
    for next in 4..200_000 {
        list.add(next);
        assert_eq!(list.remove(0), next - 4);
    }
    assert_eq!(*list, [199_996, 199_997, 199_998, 199_999]);
    for next in 0..200_000 {
        list.insert(0, next);
    }
    assert_eq!((list.len(), list.first(), list.get(199_999)), (200_004, Some(&199_999), Some(&0)));
}

#[test]
fn a_text_is_found_by_every_byte_of_it() {
    for length in 0..40 {
        let wanted: Vec<u8> = (0..length).map(|at| b'a' + at % 26).collect();
        let text = |bytes: &[u8]| Text::new(bytes.to_vec());
        let mut others = vec![text(&[wanted.as_slice(), b"x"].concat()), text(b"")];
        for at in 0..wanted.len() {
            let mut other = wanted.clone();
            other[at] = b'-';
            others.push(text(&other));
        }
        others.extend(wanted.split_last().map(|(_, rest)| text(rest)));

        assert_eq!(has_text(&others, &wanted), wanted.is_empty(), "{length}");
        others.push(text(&wanted));
        assert!(has_text(&others, &wanted), "{length}");
    }
}
