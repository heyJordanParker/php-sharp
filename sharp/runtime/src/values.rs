//! The values a test or a law is tried on, copied from Hypothesis: [`value`] makes the value of a type at an index, the
//! plainest first, and [`smaller`] makes a value smaller.
//!
//! The first values of a type are its plain ones, then the ends of its range and the constants of the code, each with
//! its neighbors, then other languages' letters, the largest numbers, infinity and not-a-number. The rest are random.
//! The same type, index, constants and seed give the same value on every machine.

/// What a value may be. A struct or a class is the tuple of what its public constructor takes.
#[derive(Clone, Debug)]
pub enum Type {
    Int {
        min: i64,
        max: i64,
    },
    /// With no end, a float may be any, not-a-number included. An end leaves not-a-number out.
    Float {
        min: Option<f64>,
        max: Option<f64>,
    },
    Bool,
    String,
    /// The types each case carries, in the order the cases are declared.
    Enum(Vec<Vec<Type>>),
    List(Box<Type>),
    Map(Box<Type>, Box<Type>),
    Set(Box<Type>),
    Tuple(Vec<Type>),
    Nullable(Box<Type>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    String(String),
    /// A case's place in its enum, and what it carries.
    Enum(usize, Vec<Value>),
    List(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Set(Vec<Value>),
    Tuple(Vec<Value>),
    Null,
}

/// The numbers and texts written in the code a test reaches.
#[derive(Debug, Default)]
pub struct Constants {
    pub ints: Vec<i64>,
    pub floats: Vec<f64>,
    pub texts: Vec<String>,
}

/// The longest random list, map, set or text.
const LONGEST: u64 = 20;

/// Letters a random text is made of: ASCII first, then other languages' letters and marks.
const LETTERS: [char; 16] = ['a', 'b', 'z', 'A', '0', '9', ' ', '-', '\'', '"', '\n', '\0', 'é', 'ß', 'Ω', '中'];

/// The value of `of` at `index`, where `seed` is a hash of the test.
#[must_use]
pub fn value(of: &Type, index: u64, constants: &Constants, seed: u64) -> Value {
    let edges = edges(of, constants);
    match edges.into_iter().nth(index as usize) {
        Some(edge) => edge,
        None => random(of, constants, &mut Random(seed ^ Random(index).next())),
    }
}

/// The values of `of` that are tried before the random ones, each once.
fn edges(of: &Type, constants: &Constants) -> Vec<Value> {
    let mut edges = Vec::new();
    let mut add = |value: Value| {
        if !edges.iter().any(|edge| same(edge, &value)) {
            edges.push(value);
        }
    };
    match of {
        Type::Int { min, max } => {
            let mut around = vec![0, 1, -1];
            for end in [*min, *max] {
                if end != i64::MIN && end != i64::MAX {
                    around.extend([end, end.saturating_add(1), end.saturating_sub(1)]);
                }
            }
            for &constant in &constants.ints {
                around.extend([constant, constant.saturating_add(1), constant.saturating_sub(1)]);
            }
            around.extend([i64::MAX, i64::MIN, *min, *max]);
            around.into_iter().filter(|int| (*min..=*max).contains(int)).for_each(|int| add(Value::Int(int)));
        }
        Type::Float { min, max } => {
            let mut around = vec![0.0, 1.0, -1.0];
            for &end in min.iter().chain(max).chain(&constants.floats) {
                around.extend([end, end.next_up(), end.next_down()]);
            }
            around.extend([f64::MAX, f64::MIN, f64::INFINITY, f64::NEG_INFINITY, f64::NAN]);
            around.into_iter().filter(|float| within(*float, *min, *max)).for_each(|float| add(Value::Float(float)));
        }
        Type::Bool => [false, true].into_iter().for_each(|bool| add(Value::Bool(bool))),
        Type::String => {
            add(Value::String(String::new()));
            add(Value::String("a".to_string()));
            for constant in &constants.texts {
                let shorter: String = constant.chars().take(constant.chars().count().saturating_sub(1)).collect();
                for text in [constant.clone(), shorter, format!("{constant}a")] {
                    add(Value::String(text));
                }
            }
            for text in ["é", "Ω", "中"] {
                add(Value::String(text.to_string()));
            }
        }
        Type::Enum(cases) => {
            for (case, fields) in cases.iter().enumerate() {
                add(Value::Enum(case, fields.iter().map(|field| plain(field, constants)).collect()));
            }
            for (case, fields) in cases.iter().enumerate() {
                for values in rows(fields, constants) {
                    add(Value::Enum(case, values));
                }
            }
        }
        Type::List(element) => {
            add(Value::List(Vec::new()));
            edges_of(element, constants).for_each(|value| add(Value::List(vec![value])));
        }
        Type::Set(element) => {
            add(Value::Set(Vec::new()));
            edges_of(element, constants).for_each(|value| add(Value::Set(vec![value])));
        }
        Type::Map(key, held) => {
            add(Value::Map(Vec::new()));
            let plain = plain(held, constants);
            edges_of(key, constants).for_each(|key| add(Value::Map(vec![(key, plain.clone())])));
        }
        Type::Tuple(fields) => rows(fields, constants).into_iter().for_each(|values| add(Value::Tuple(values))),
        Type::Nullable(inner) => {
            add(Value::Null);
            edges_of(inner, constants).for_each(&mut add);
        }
    }
    edges
}

fn edges_of(of: &Type, constants: &Constants) -> impl Iterator<Item = Value> {
    edges(of, constants).into_iter()
}

/// The first value of `of`. A type has one unless its range holds nothing, which the condition's proof rules out.
fn plain(of: &Type, constants: &Constants) -> Value {
    edges_of(of, constants).next().unwrap_or(Value::Null)
}

/// Rows of values for `fields`: every field plain, then each field's own edges beside the plain others.
fn rows(fields: &[Type], constants: &Constants) -> Vec<Vec<Value>> {
    let plains: Vec<Value> = fields.iter().map(|field| plain(field, constants)).collect();
    let mut rows = vec![plains.clone()];
    for (at, field) in fields.iter().enumerate() {
        for edge in edges_of(field, constants).skip(1) {
            let mut row = plains.clone();
            row[at] = edge;
            rows.push(row);
        }
    }
    rows
}

/// A random value of `of`. One in four of the values inside it is one of its type's edges, so they meet each other.
fn random(of: &Type, constants: &Constants, random_: &mut Random) -> Value {
    match of {
        Type::Int { min, max } => {
            // Half of the numbers are small, where a program's own limits are.
            let (low, high) = if random_.below(2) == 0 {
                ((*min).max(-1000).min(*max), (*max).min(1000).max(*min))
            } else {
                (*min, *max)
            };
            let span = (i128::from(high) - i128::from(low) + 1) as u128;
            Value::Int((i128::from(low) + (u128::from(random_.next()) % span) as i128) as i64)
        }
        #[expect(clippy::float_arithmetic, reason = "a random float of a range is float arithmetic")]
        Type::Float { min, max } => {
            let (low, high) = (min.unwrap_or(f64::MIN).max(f64::MIN), max.unwrap_or(f64::MAX).min(f64::MAX));
            let float = match random_.below(3) {
                // Any float of any size, when its bits fall in the range.
                0 => f64::from_bits(random_.next()),
                // A small one, to the cent.
                1 => (random_.below(200_001) as f64 - 100_000.0) / 100.0,
                _ => {
                    let part = (random_.next() >> 11) as f64 / (1u64 << 53) as f64;
                    high.mul_add(part, low * (1.0 - part))
                }
            };
            // A float outside the range becomes its nearest end, and not-a-number the low one.
            Value::Float(if within(float, *min, *max) { float } else { float.max(low).min(high) })
        }
        Type::Bool => Value::Bool(random_.below(2) == 1),
        Type::String => {
            let length = random_.below(LONGEST + 1) as usize;
            let letter = || LETTERS[random_.below(LETTERS.len() as u64) as usize];
            Value::String(std::iter::repeat_with(letter).take(length).collect())
        }
        Type::Enum(cases) => {
            let case = random_.below(cases.len() as u64) as usize;
            Value::Enum(case, cases[case].iter().map(|field| inner(field, constants, random_)).collect())
        }
        Type::List(element) => {
            let length = random_.below(LONGEST + 1) as usize;
            Value::List(std::iter::repeat_with(|| inner(element, constants, random_)).take(length).collect())
        }
        Type::Set(element) => {
            let mut members: Vec<Value> = Vec::new();
            for _ in 0..random_.below(LONGEST + 1) {
                let member = inner(element, constants, random_);
                if !members.iter().any(|earlier| same(earlier, &member)) {
                    members.push(member);
                }
            }
            Value::Set(members)
        }
        Type::Map(key, held) => {
            let mut entries: Vec<(Value, Value)> = Vec::new();
            for _ in 0..random_.below(LONGEST + 1) {
                let entry = (inner(key, constants, random_), inner(held, constants, random_));
                if !entries.iter().any(|(earlier, _)| same(earlier, &entry.0)) {
                    entries.push(entry);
                }
            }
            Value::Map(entries)
        }
        Type::Tuple(fields) => Value::Tuple(fields.iter().map(|field| inner(field, constants, random_)).collect()),
        Type::Nullable(of) => {
            if random_.below(8) == 0 {
                Value::Null
            } else {
                inner(of, constants, random_)
            }
        }
    }
}

fn inner(of: &Type, constants: &Constants, random_: &mut Random) -> Value {
    if random_.below(4) == 0 {
        let mut edges = edges(of, constants);
        if !edges.is_empty() {
            return edges.swap_remove(random_.below(edges.len() as u64) as usize);
        }
    }
    random(of, constants, random_)
}

/// The values to try in place of `value`, the smallest first. Each is simpler than `value`, so taking one again and
/// again ends.
#[must_use]
pub fn smaller(of: &Type, value: &Value) -> Vec<Value> {
    match (of, value) {
        (Type::Int { min, max }, Value::Int(int)) => {
            smaller_int(*int, *min, *max).into_iter().map(Value::Int).collect()
        }
        (Type::Float { min, max }, Value::Float(float)) => {
            smaller_float(*float, *min, *max).into_iter().map(Value::Float).collect()
        }
        (Type::Bool, Value::Bool(true)) => vec![Value::Bool(false)],
        (Type::String, Value::String(text)) => smaller_text(text).into_iter().map(Value::String).collect(),
        (Type::Enum(cases), Value::Enum(case, fields)) => {
            let constants = Constants::default();
            let earlier = cases[..*case]
                .iter()
                .enumerate()
                .map(|(at, types)| Value::Enum(at, types.iter().map(|field| plain(field, &constants)).collect()));
            let carried = smaller_row(cases[*case].iter(), fields).map(|fields| Value::Enum(*case, fields));
            earlier.chain(carried).collect()
        }
        (Type::List(element), Value::List(elements)) => {
            let mut lists = shorter(elements);
            lists.extend(smaller_row(std::iter::repeat(&**element), elements));
            lists.into_iter().map(Value::List).collect()
        }
        (Type::Set(element), Value::Set(members)) => {
            let mut sets = shorter(members);
            sets.extend(
                smaller_row(std::iter::repeat(&**element), members)
                    .filter(|set| set.iter().enumerate().all(|(at, one)| !set[..at].iter().any(|x| same(x, one)))),
            );
            sets.into_iter().map(Value::Set).collect()
        }
        (Type::Map(key, held), Value::Map(entries)) => {
            let mut maps = shorter(entries);
            for (at, (at_key, at_held)) in entries.iter().enumerate() {
                let others = entries.iter().enumerate().filter(|(other, _)| *other != at);
                let keys = smaller(key, at_key)
                    .into_iter()
                    .filter(|key| !others.clone().any(|(_, (earlier, _))| same(earlier, key)))
                    .map(|key| (key, at_held.clone()));
                let values = smaller(held, at_held).into_iter().map(|held| (at_key.clone(), held));
                for entry in keys.chain(values) {
                    let mut map = entries.clone();
                    map[at] = entry;
                    maps.push(map);
                }
            }
            maps.into_iter().map(Value::Map).collect()
        }
        (Type::Tuple(types), Value::Tuple(fields)) => smaller_row(types.iter(), fields).map(Value::Tuple).collect(),
        (Type::Nullable(inner), value) if *value != Value::Null => {
            std::iter::once(Value::Null).chain(smaller(inner, value)).collect()
        }
        _ => Vec::new(),
    }
}

/// `values` with one of them made smaller.
fn smaller_row<'values>(
    types: impl Iterator<Item = &'values Type> + 'values,
    values: &'values [Value],
) -> impl Iterator<Item = Vec<Value>> + 'values {
    types.zip(values).enumerate().flat_map(move |(at, (of, value))| {
        smaller(of, value).into_iter().map(move |one| {
            let mut row = values.to_vec();
            row[at] = one;
            row
        })
    })
}

/// `values` with some of them taken out: all, then each half, then each one.
fn shorter<Item>(values: &[Item]) -> Vec<Vec<Item>>
where
    Item: Clone,
{
    let length = values.len();
    let mut shorter = Vec::new();
    if length == 0 {
        return shorter;
    }
    shorter.push(Vec::new());
    if length > 2 {
        shorter.push(values[..length / 2].to_vec());
        shorter.push(values[length / 2..].to_vec());
    }
    if length > 1 {
        for at in 0..length {
            let mut without = values.to_vec();
            without.remove(at);
            shorter.push(without);
        }
    }
    shorter
}

/// Numbers from the one in the range nearest 0 toward `int`, each step halving what is left, so taking the first that
/// still fails finds the smallest one that does.
fn smaller_int(int: i64, min: i64, max: i64) -> Vec<i64> {
    let target = 0.clamp(min, max);
    let mut smaller = Vec::new();
    if int < 0 && int > i64::MIN && -int <= max {
        smaller.push(-int);
    }
    let mut left = i128::from(int) - i128::from(target);
    while left != 0 {
        smaller.push((i128::from(int) - left) as i64);
        left /= 2;
    }
    smaller
}

/// Simpler floats: nearer 0 or the end of the range nearest it, or with no fraction.
#[expect(clippy::float_arithmetic, reason = "a simpler float is found by float arithmetic")]
fn smaller_float(float: f64, min: Option<f64>, max: Option<f64>) -> Vec<f64> {
    let target = 0.0f64.max(min.unwrap_or(f64::NEG_INFINITY)).min(max.unwrap_or(f64::INFINITY));
    if float.to_bits() == target.to_bits() {
        return Vec::new();
    }
    let candidates = if float.is_nan() {
        vec![target, f64::INFINITY]
    } else if float.is_infinite() {
        vec![target, if float > 0.0 { f64::MAX } else { f64::MIN }]
    } else {
        let left = float - target;
        vec![target, -float, float.trunc(), float - left / 2.0, float - left / 1024.0, float - left.signum()]
    };
    let simpler = |one: f64| {
        if float.is_nan() || float.is_infinite() {
            return true;
        }
        let nearer = (one - target).abs() < (float - target).abs();
        let whole = one.fract() == 0.0 && float.fract() != 0.0 && (one - target).abs() <= (float - target).abs();
        nearer || whole || (float < 0.0 && one == -float)
    };
    candidates.into_iter().filter(|one| within(*one, min, max) && simpler(*one)).collect()
}

/// Shorter texts, then the same text with one more of its letters made `a`.
fn smaller_text(text: &str) -> Vec<String> {
    let letters: Vec<char> = text.chars().collect();
    let mut smaller: Vec<String> = shorter(&letters).into_iter().map(|letters| letters.into_iter().collect()).collect();
    for (at, &letter) in letters.iter().enumerate() {
        if letter != 'a' {
            let mut with = letters.clone();
            with[at] = 'a';
            smaller.push(with.into_iter().collect());
        }
    }
    smaller
}

fn within(float: f64, min: Option<f64>, max: Option<f64>) -> bool {
    min.is_none_or(|min| float >= min) && max.is_none_or(|max| float <= max)
}

/// Whether two values are one, where not-a-number is one with itself.
fn same(one: &Value, other: &Value) -> bool {
    match (one, other) {
        (Value::Float(one), Value::Float(other)) => one.to_bits() == other.to_bits(),
        _ => one == other,
    }
}

/// SplitMix64, whose numbers follow from its seed alone.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    /// A number from 0 up to, not including, `most`.
    fn below(&mut self, most: u64) -> u64 {
        self.next() % most
    }
}
