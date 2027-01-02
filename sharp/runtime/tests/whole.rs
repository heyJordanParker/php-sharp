use std::mem::ManuallyDrop;

use sharp_runtime::value::Key;
use sharp_runtime::value::Keyed;
use sharp_runtime::value::List;
use sharp_runtime::value::Reference;
use sharp_runtime::value::Text;
use sharp_runtime::value::whole;

/// Numbers that come back, in an order no rule of a table gives.
fn numbers(count: i64, within: i64) -> Vec<i64> {
    (0..count).map(|turn| (turn * turn * 31 + turn * 17).rem_euclid(within) - within / 3).collect()
}

fn texts(numbers: &[i64]) -> Vec<Text> {
    numbers.iter().map(|number| Text::new(format!("t{number}").into_bytes())).collect()
}

/// The table of these entries, each put by itself.
fn put<'value>(entries: impl Iterator<Item = (Key, &'value i64)>) -> Keyed {
    let mut table = Keyed::new(false);
    for (key, value) in entries {
        table.put(key, [value.cast_unsigned(), 0]);
    }

    table
}

/// Every entry in its order, as texts.
fn listed(table: &Keyed) -> Vec<(String, u64)> {
    let listed = table.iter().map(|(key, value)| match &*key {
        Key::Word(word) => (word.to_string(), value[0]),
        Key::Text(text) => (String::from_utf8_lossy(text).into_owned(), value[0]),
        Key::Object(_) => ("object".to_owned(), 0),
    });
    let listed: Vec<_> = listed.collect();
    assert_eq!(listed.len(), table.len(), "each entry is listed once");
    for (key, value) in table.iter() {
        assert_eq!(table.find(&key), Some(value), "a key that is listed is found");
    }

    listed
}

/// A list as compiled code gives one it made for the call alone.
fn lent<T>(values: Vec<T>) -> ManuallyDrop<List<T>>
where
    T: 'static,
{
    ManuallyDrop::new(List::new(values))
}

/// What another holder keeps while a function reads it.
fn lend<T>(held: &T) -> ManuallyDrop<T> {
    // SAFETY: the copy is never dropped, so the one it was read from stays its one holder.
    ManuallyDrop::new(unsafe { std::ptr::read(held) })
}

const SIZES: [(i64, i64); 7] = [(0, 1), (1, 5), (9, 4), (64, 64), (500, 40), (500, 90_000), (3000, 2)];

#[test]
fn a_set_of_a_list_holds_each_value_where_it_comes_first() {
    for (count, within) in SIZES {
        let held = numbers(count, within);
        let right = put(held.iter().map(|&number| (Key::Word(number), &0)));
        assert_eq!(listed(&whole::sharp_set_of_ints(lent(held.clone()))), listed(&right));
        let words = texts(&held);
        let right = put(words.iter().map(|text| (Key::Text(text.clone()), &0)));
        assert_eq!(listed(&whole::sharp_set_of_texts(lent(words))), listed(&right));
    }
}

#[test]
fn two_sets_join_meet_and_part_as_their_elements_do() {
    for (count, within) in SIZES {
        let (one, two) = (numbers(count, within), numbers(count / 2 + 3, within + 7));
        let set = |numbers: &[i64]| {
            let mut set = put(numbers.iter().map(|&number| (Key::Word(number), &0)));
            // A gap where an element was is no element.
            set.remove(&Key::Word(numbers.first().copied().unwrap_or(0)));

            set
        };
        let (left, right) = (set(&one), set(&two));
        let elements = |set: &Keyed| listed(set).into_iter().map(|(element, _)| element).collect::<Vec<_>>();
        let (ones, twos) = (elements(&left), elements(&right));
        let joined: Vec<_> =
            ones.iter().chain(twos.iter().filter(|element| !ones.contains(element))).cloned().collect();
        let both: Vec<_> = ones.iter().filter(|element| twos.contains(element)).cloned().collect();
        let alone: Vec<_> = ones.iter().filter(|element| !twos.contains(element)).cloned().collect();
        assert_eq!(elements(&whole::sharp_set_union(lend(&left), lend(&right))), joined);
        let met = whole::sharp_set_intersect(lend(&left), lend(&right));
        assert_eq!(elements(&met), both);
        assert_eq!(elements(&whole::sharp_set_subtract(lend(&left), lend(&right))), alone);
        assert_eq!(whole::sharp_set_is_subset(lend(&left), lend(&right)), alone.is_empty());
        assert!(whole::sharp_set_is_subset(lend(&met), lend(&right)));
    }
}

#[test]
fn a_map_of_a_list_holds_the_last_value_of_each_key_or_all_of_them() {
    for (count, within) in SIZES {
        let keys = numbers(count, within);
        let values: Vec<i64> = (0..count).collect();
        let right = put(keys.iter().zip(&values).map(|(&key, value)| (Key::Word(key), value)));
        let found = whole::sharp_list_associated_words_by_ints(lent(values.clone()), lent(keys.clone()));
        assert_eq!(listed(&found), listed(&right));
        let words = texts(&keys);
        let grouped = whole::sharp_list_grouped_words_by_texts(lent(values.clone()), lent(words.clone()));
        let order: Vec<String> = listed(&grouped).into_iter().map(|(key, _)| key).collect();
        let first = put(words.iter().zip(&values).map(|(key, value)| (Key::Text(key.clone()), value)));
        assert_eq!(order, listed(&first).into_iter().map(|(key, _)| key).collect::<Vec<_>>());
        for (key, group) in grouped.iter() {
            // SAFETY: each value of the table is a `List` of words, which the table holds.
            let group: &List<i64> = unsafe { &*std::ptr::from_ref(group).cast() };
            let wanted = words.iter().zip(&values).filter(|(word, _)| Key::Text((*word).clone()) == *key);
            assert!(group.iter().eq(wanted.map(|(_, value)| value)));
        }
        let kept: Vec<bool> = first.iter().map(|(_, value)| value[0] % 3 == 1).collect();
        let wanted: Vec<_> = listed(&first).into_iter().filter(|(_, value)| value % 3 == 1).collect();
        assert_eq!(listed(&whole::sharp_table_filtered(lend(&first), lent(kept))), wanted);
        let numbered = whole::sharp_list_numbered_words(lent(keys.clone()));
        assert!(numbered.iter().map(|(_, value)| value[0].cast_signed()).eq(keys));
    }
}

#[test]
fn a_map_counts_a_holder_of_each_object_it_takes_and_lets_go_of_each() {
    let values = texts(&numbers(40, 9));
    let holders = || values.iter().map(Text::holders).collect::<Vec<_>>();
    let keys = List::new(numbers(40, 6));
    let objects = List::new(values.clone());
    // SAFETY: a `Text` is a `Reference`, one pointer each.
    let references: List<Reference> = unsafe { std::mem::transmute(objects.clone()) };
    let set = whole::sharp_set_of_texts(lend(&objects));
    let joined = whole::sharp_set_union(lend(&set), lend(&set));
    let met = whole::sharp_set_intersect(lend(&joined), lend(&set));
    let grouped = whole::sharp_list_grouped_references_by_ints(lend(&references), lend(&keys));
    let named = whole::sharp_list_associated_references_by_texts(lend(&references), lend(&objects));
    let kept = whole::sharp_table_filtered(lend(&named), lend(&List::new(vec![true; named.len()])));
    assert_eq!((met.len(), kept.len()), (set.len(), named.len()));
    assert!(holders().iter().all(|&held| held > 2));
    drop((set, joined, met, grouped, named, kept));
    assert!(holders().iter().all(|&held| held == 2), "{:?}", holders());
    drop((objects, references));
    assert!(holders().iter().all(|&held| held == 1), "{:?}", holders());
}
