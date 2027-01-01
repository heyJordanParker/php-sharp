//! Random work on the values compiled code holds, `string`, `List` and PHP's array, beside a model of plain `Vec`s. Each
//! value of the pool is read again after every few steps, so a write that reaches another holder's value shows at once,
//! and a round's memory is all given back at its end. `values <seed> <seconds> [<threads>]`

use std::mem::ManuallyDrop;
use std::time::Duration;
use std::time::Instant;

use sharp_runtime::cycles::gc_collect_cycles;
use sharp_runtime::memory::memory_get_usage;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::parallel;
use sharp_runtime::value::Key;
use sharp_runtime::value::Keyed;
use sharp_runtime::value::List;
use sharp_runtime::value::Text;
use sharp_runtime::value::sharp_table_keys;
use sharp_runtime::value::sharp_text_append;
use sharp_runtime::value::sharp_text_compare;
use sharp_runtime::value::sharp_text_equals;
use sharp_runtime::value::sharp_text_join;
use sharp_runtime::value::sharp_text_join_onto;
use sharp_runtime::value::sharp_text_lines;

#[allow(improper_ctypes)]
unsafe extern "C" {
    safe fn sharp_text_append_byte(text: Text, byte: u8) -> Text;
    safe fn sharp_text_splice(text: &mut Text, from: i64, to: i64, put: ManuallyDrop<Text>);
    safe fn sharp_text_until(text: ManuallyDrop<Text>, delimiter: ManuallyDrop<Text>, start: i64) -> i64;
}

const POOL: usize = 8;

struct Chance(u64);

impl Chance {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;

        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound.max(1) as u64) as usize
    }

    fn bytes(&mut self) -> Vec<u8> {
        let length = match self.below(12) {
            0 => self.below(6000),
            1 => 15 + self.below(20),
            2 => self.below(300),
            _ => self.below(12),
        };
        let plain = self.below(3) > 0;

        (0..length).map(|_| if plain { b'a' + self.below(4) as u8 } else { self.next() as u8 }).collect()
    }
}

#[derive(Clone, PartialEq, Debug)]
enum Model {
    Null,
    Int(i64),
    Float(f64),
    Text(Vec<u8>),
    Array(Entries),
}

#[derive(Clone, PartialEq, Debug)]
enum Name {
    Word(i64),
    Text(Vec<u8>),
}

/// An array's entries in order, and the key its next one takes.
#[derive(Clone, PartialEq, Debug)]
struct Entries(Vec<(Name, Model)>, i64);

impl Entries {
    fn put(&mut self, name: Name, value: Model) {
        if let Name::Word(word) = name {
            self.1 = self.1.max(word + 1);
        }
        match self.0.iter_mut().find(|(held, _)| *held == name) {
            Some((_, held)) => *held = value,
            None => self.0.push((name, value)),
        }
    }

    fn next(&self) -> i64 {
        if self.1 == i64::MIN { 0 } else { self.1 }
    }
}

fn same(value: &Mixed, model: &Model) -> bool {
    match (value, model) {
        (Mixed::Null, Model::Null) => true,
        (Mixed::Int(value), Model::Int(model)) => value == model,
        (Mixed::Float(value), Model::Float(model)) => value.to_bits() == model.to_bits(),
        (Mixed::String(value), Model::Text(model)) => **value == **model,
        (Mixed::Array(value), Model::Array(model)) => {
            value.len() == model.0.len()
                && value.iter().zip(&model.0).all(|((key, value), (name, model))| {
                    same(&value, model)
                        && match (&key, name) {
                            (Key::Word(key), Name::Word(name)) => key == name,
                            (Key::Text(key), Name::Text(name)) => **key == **name,
                            _ => false,
                        }
                })
        }
        _ => false,
    }
}

struct Pool {
    texts: Vec<(Text, Vec<u8>)>,
    arrays: Vec<(Array, Entries)>,
    words: Vec<(List<i64>, Vec<i64>)>,
    lists: Vec<(List<Text>, Vec<Vec<u8>>)>,
    tables: Vec<(Keyed, Vec<(Name, u64)>)>,
}

impl Pool {
    fn new() -> Self {
        let empty = Entries(Vec::new(), i64::MIN);

        Self {
            texts: (0..POOL).map(|_| (Text::of(b""), Vec::new())).collect(),
            arrays: (0..POOL).map(|_| (Array::new(), empty.clone())).collect(),
            words: (0..POOL).map(|_| (List::new(Vec::new()), Vec::new())).collect(),
            lists: (0..POOL).map(|_| (List::new(Vec::new()), Vec::new())).collect(),
            tables: (0..POOL).map(|_| (Keyed::new(false), Vec::new())).collect(),
        }
    }

    fn value(&self, chance: &mut Chance) -> (Mixed, Model) {
        let at = chance.below(POOL);
        match chance.below(6) {
            0 => (Mixed::Null, Model::Null),
            1 => (Mixed::Int(at as i64), Model::Int(at as i64)),
            2 => (Mixed::Float(-0.5), Model::Float(-0.5)),
            3 | 4 => (Mixed::String(self.texts[at].0.clone()), Model::Text(self.texts[at].1.clone())),
            // A model deeper than this takes more time to compare than the runtime's steps do.
            _ if self.arrays[at].1.0.iter().any(|(_, one)| matches!(one, Model::Array(held) if held.0.iter().any(|(_, one)| matches!(one, Model::Array(_))))) => {
                (Mixed::Null, Model::Null)
            }
            _ => (Mixed::Array(self.arrays[at].0.clone()), Model::Array(self.arrays[at].1.clone())),
        }
    }

    fn key(&self, chance: &mut Chance) -> (Key, Name) {
        let word = match chance.below(8) {
            0 => -(chance.below(5) as i64),
            1 => 1_000_000_000_000 + chance.below(9) as i64,
            2 | 3 => {
                let text = &self.texts[chance.below(POOL)];

                return (Key::Text(text.0.clone()), Name::Text(text.1.clone()));
            }
            _ => chance.below(12) as i64,
        };

        (Key::Word(word), Name::Word(word))
    }

    fn text(&mut self, chance: &mut Chance) {
        let (at, other) = (chance.below(POOL), chance.below(POOL));
        let (taken, model) = std::mem::replace(&mut self.texts[at], (Text::of(b""), Vec::new()));
        let part = |bytes: &[u8]| [bytes.as_ptr() as u64, bytes.len() as u64];
        self.texts[at] = match chance.below(12) {
            0 => {
                let bytes = chance.bytes();

                (Text::new(bytes.clone()), bytes)
            }
            1 => {
                let bytes = chance.bytes();

                (Text::of(&bytes), bytes)
            }
            2 => self.texts[other].clone(),
            3 if !model.is_empty() => {
                let from = chance.below(model.len());
                let to = from + chance.below(model.len() - from + 1);

                (taken.view(from..to), model[from..to].to_vec())
            }
            4 | 5 => {
                // The text, other texts and numbers go after it.
                let number = chance.next() as i64 >> chance.below(48);
                let held = self.texts[other].clone();
                let own = chance.below(model.len() + 1);
                let parts = [part(&held.0), [number as u64, u64::MAX], part(&taken[own..])];
                let count = 1 + chance.below(3);
                let mut grown = model.clone();
                for bytes in [&held.1[..], number.to_string().as_bytes(), &model[own..]].iter().take(count) {
                    grown.extend_from_slice(bytes);
                }
                // SAFETY: the array holds its parts, whose bytes the pool keeps.
                (unsafe { sharp_text_append(taken, parts.as_ptr(), count) }, grown)
            }
            6 => {
                let byte = chance.below(128) as u8;
                let (mut text, mut grown) = (taken, model);
                for _ in 0..chance.below(40) {
                    text = sharp_text_append_byte(text, byte);
                    grown.push(byte);
                }

                (text, grown)
            }
            7 => {
                let from = chance.below(model.len() + 1);
                let to = from + chance.below(model.len() - from + 1);
                let put = self.texts[other].clone();
                let (mut text, mut changed) = (taken, model);
                sharp_text_splice(&mut text, from as i64, to as i64, lent(&put.0));
                changed.splice(from..to, put.1);

                (text, changed)
            }
            8 => {
                let parts = [part(&taken), part(&self.texts[other].0)];
                // SAFETY: as above.
                let joined = unsafe { sharp_text_join(parts.as_ptr(), 2) };

                (joined, [&model[..], &self.texts[other].1].concat())
            }
            9 => {
                let held = self.texts[other].clone();
                let parts = [part(&held.0)];
                // SAFETY: as above.
                let joined = unsafe { sharp_text_join_onto(taken, parts.as_ptr(), 1) };

                (joined, [&model[..], &held.1].concat())
            }
            10 => {
                let pieces = taken.cut(b'a');
                let expected: Vec<&[u8]> = model.split(|&byte| byte == b'a').collect();
                assert!(pieces.iter().map(|piece| &**piece).eq(expected.iter().copied()), "cut");
                let at = chance.below(pieces.len());

                (pieces[at].clone(), expected[at].to_vec())
            }
            _ => {
                let (one, two) = (&taken, &self.texts[other].0);
                let found = memchr_all(&model, &self.texts[other].1).map_or(model.len(), |at| at);
                if !two.is_empty() {
                    assert_eq!(sharp_text_until(lent(one), lent(two), 0), found as i64, "until");
                }
                assert_eq!(sharp_text_compare(lent(one), lent(two)), model.cmp(&self.texts[other].1) as i64, "compare");
                let lines = sharp_text_lines(lent(one));
                assert_eq!(lines.iter().map(|line| line.len()).sum::<usize>(), lengths_of_lines(&model), "lines");

                (taken, model)
            }
        };
        let [one, two] = [at, other].map(|at| Some(self.texts[at].0.clone()));
        assert_eq!(sharp_text_equals(lent(&one), lent(&two)), self.texts[at].1 == self.texts[other].1, "equals");
    }

    fn array(&mut self, chance: &mut Chance) {
        let at = chance.below(POOL);
        let (value, model) = self.value(chance);
        let (key, name) = self.key(chance);
        match chance.below(12) {
            0 => self.arrays[at] = self.arrays[chance.below(POOL)].clone(),
            1 if chance.below(4) == 0 => self.arrays[at] = (Array::new(), Entries(Vec::new(), i64::MIN)),
            2..=4 => {
                let (array, entries) = &mut self.arrays[at];
                array.push(value);
                let next = entries.next();
                entries.put(Name::Word(next), model);
            }
            5 | 6 => {
                let (array, entries) = &mut self.arrays[at];
                array.insert(key, value);
                entries.put(name, model);
            }
            7 | 8 => {
                let (array, entries) = &mut self.arrays[at];
                let held = entries.0.iter().position(|(held, _)| *held == name);
                assert_eq!(array.remove(&key), held.is_some(), "remove");
                if let Some(held) = held {
                    // A list that loses an entry goes on counting past it.
                    entries.0.remove(held);
                }
            }
            9 => {
                let (array, entries) = &self.arrays[at];
                let held = entries.0.iter().find(|(held, _)| *held == name);
                let found = array.get(&key);
                assert_eq!(found.is_some(), held.is_some(), "get");
                assert!(found.zip(held).is_none_or(|(found, (_, held))| same(&found, held)), "get");
                assert_eq!(array.is_set(&key), held.is_some_and(|(_, held)| *held != Model::Null), "is_set");
            }
            _ => {
                let (array, entries) = &self.arrays[at];
                assert!(array.first().zip(entries.0.first()).is_none_or(|(one, two)| same(&one.1, &two.1)), "first");
                assert!(array.last().zip(entries.0.last()).is_none_or(|(one, two)| same(&one.1, &two.1)), "last");
            }
        }
    }

    fn list(&mut self, chance: &mut Chance) {
        let (at, other) = (chance.below(POOL), chance.below(POOL));
        let number = chance.next() as i64;
        match chance.below(8) {
            0 => self.words[at] = self.words[other].clone(),
            1 => self.lists[at] = self.lists[other].clone(),
            2 | 3 => {
                let (list, model) = &mut self.words[at];
                for _ in 0..chance.below(20) {
                    list.add(number);
                    model.push(number);
                }
            }
            4 => {
                let text = self.texts[other].clone();
                let (list, model) = &mut self.lists[at];
                list.add(text.0);
                model.push(text.1);
            }
            5 if !self.lists[at].1.is_empty() => {
                let text = self.texts[other].clone();
                let (list, model) = &mut self.lists[at];
                let place = chance.below(model.len());
                list.set(place, text.0);
                model[place] = text.1;
            }
            6 => {
                let (list, model) = &mut self.lists[at];
                let length = chance.below(model.len() + 1);
                list.change(|held| held.truncate(length));
                model.truncate(length);
            }
            _ => {
                let (list, model) = &mut self.words[at];
                let length = chance.below(model.len() + 1);
                list.change(|held| held.truncate(length));
                model.truncate(length);
            }
        }
    }

    fn table(&mut self, chance: &mut Chance) {
        let at = chance.below(POOL);
        let (key, name) = self.key(chance);
        let word = chance.next();
        match chance.below(8) {
            0 => self.tables[at] = self.tables[chance.below(POOL)].clone(),
            1 if chance.below(4) == 0 => {
                self.tables[at].0.clear();
                self.tables[at].1.clear();
            }
            2 | 3 => {
                let (table, model) = &mut self.tables[at];
                let held = model.iter().position(|(held, _)| *held == name);
                assert_eq!(table.remove(&key), held.is_some(), "table remove");
                if let Some(held) = held {
                    model.remove(held);
                }
            }
            _ => {
                let (table, model) = &mut self.tables[at];
                let held = model.iter_mut().find(|(held, _)| *held == name);
                assert_eq!(table.put(key, [word, 1]), held.is_none(), "table put");
                match held {
                    Some((_, held)) => *held = word,
                    None => model.push((name, word)),
                }
            }
        }
    }

    fn check(&self) {
        for (at, (text, model)) in self.texts.iter().enumerate() {
            assert!(**text == **model, "text {at}: {:?} is {:?}", &**text, model);
        }
        for (at, (array, model)) in self.arrays.iter().enumerate() {
            assert!(same(&Mixed::Array(array.clone()), &Model::Array(model.clone())), "array {at}: {model:?}");
        }
        for (list, model) in &self.words {
            assert!(**list == **model, "list of ints");
        }
        for (list, model) in &self.lists {
            assert!(list.iter().map(|text| &**text).eq(model.iter().map(Vec::as_slice)), "list of strings");
        }
        for (table, model) in &self.tables {
            assert_eq!(table.len(), model.len(), "table length");
            for ((key, slot), (name, word)) in table.iter().zip(model) {
                let held = match (&*key, name) {
                    (Key::Word(key), Name::Word(name)) => key == name,
                    (Key::Text(key), Name::Text(name)) => **key == **name,
                    _ => false,
                };
                assert!(held && slot[0] == *word, "table entry");
            }
        }
        // A list of the keys of a table of `int` keys holds each.
        if let Some((table, model)) =
            self.tables.iter().find(|(_, model)| model.iter().all(|(name, _)| matches!(name, Name::Word(_))))
        {
            let keys = sharp_table_keys(lent(table), 0);
            // SAFETY: the keys of such a table are a `List<int>`.
            let keys = unsafe { std::mem::transmute::<sharp_runtime::value::Reference, List<i64>>(keys) };
            assert_eq!(keys.len(), model.len(), "table keys");
        }
    }
}

/// The value as a call takes it that leaves its holder with the caller.
fn lent<T>(value: &T) -> ManuallyDrop<T> {
    // SAFETY: the copy is never dropped, and no call keeps it.
    ManuallyDrop::new(unsafe { std::ptr::read(value) })
}

fn memchr_all(text: &[u8], wanted: &[u8]) -> Option<usize> {
    if wanted.is_empty() { Some(0) } else { text.windows(wanted.len()).position(|window| window == wanted) }
}

/// How many bytes the lines of the text hold, its `\n`, `\r\n` and `\r` left out.
fn lengths_of_lines(text: &[u8]) -> usize {
    text.iter().filter(|&&byte| byte != b'\n' && byte != b'\r').count()
}

fn round(seed: u64, steps: usize) {
    let mut chance = Chance(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut pool = Pool::new();
    let only: Option<usize> = std::env::var("ONLY").ok().and_then(|one| one.parse().ok());
    for step in 0..steps {
        match only.unwrap_or_else(|| chance.below(5)) {
            0 | 1 => pool.text(&mut chance),
            2 => pool.array(&mut chance),
            3 => pool.list(&mut chance),
            _ => pool.table(&mut chance),
        }
        if step % 8 == 0 {
            pool.check();
        }
    }
    pool.check();
}

fn main() {
    let mut given = std::env::args().skip(1).map(|one| one.parse::<u64>().expect("a number"));
    let (first, seconds) = (given.next().unwrap_or(1), given.next().unwrap_or(10));
    let threads = given.next().unwrap_or(1) as usize;
    let started = Instant::now();
    let mut seed = first;
    let mut held = Vec::new();
    while started.elapsed() < Duration::from_secs(seconds) {
        let from = seed;
        let run = |index: usize| {
            let seed = from + index as u64;
            if std::panic::catch_unwind(|| round(seed, 400)).is_err() {
                eprintln!("seed {seed} fails");
                std::process::abort();
            }
        };
        if threads > 1 {
            // SAFETY: each round holds only values of its own.
            unsafe { parallel::each(200, threads, Duration::ZERO, &run) };
        } else {
            (0..200).for_each(|index| {
                if std::env::var_os("SHOW").is_some() {
                    eprintln!("seed {}", from + index as u64);
                }
                run(index);
            });
        }
        seed += 200;
        let _ = gc_collect_cycles();
        held.push(memory_get_usage());
    }
    let (early, last) = (held[held.len() / 2], held[held.len() - 1]);
    println!("values: seeds {first} to {seed} on {threads} threads, {early} bytes held halfway and {last} at the end");
}
