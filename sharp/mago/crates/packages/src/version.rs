//! Versions and version ranges, written as Composer writes them on Packagist. A range is the set of versions it takes,
//! so the solver intersects and joins them.

use std::fmt;

use version_ranges::Ranges;

/// The versions a range takes.
pub type Set = Ranges<Version>;

/// How far along a release is. A patch release follows the stable one it patches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stability {
    Dev,
    Alpha,
    Beta,
    Rc,
    Stable,
    Patch,
}

/// The number Composer writes for the `x` of a branch as `1.x-dev`, so its versions sort after the branch's releases.
const ANY: u64 = 9_999_999;

/// One version of a package. A branch, as `dev-main`, sorts below every numbered version, and a range takes it only by
/// its name, by `*` or by `!=`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Version {
    Branch(String),
    Release { numbers: [u64; 4], stability: Stability, suffix: u64 },
}

/// A numbered version as it was written: how many numbers, and whether it named a stability.
struct Written {
    numbers: [u64; 4],
    count: usize,
    stability: Option<Stability>,
    suffix: u64,
}

impl Written {
    fn parse(text: &str) -> Option<Self> {
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        let text = text.split_once('+').map_or(text, |(version, _)| version);

        let mut numbers = [0; 4];
        let mut count = 0;
        let mut rest = text;
        loop {
            let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            let number = match rest.get(..1) {
                Some("x" | "X" | "*") if count > 0 => {
                    rest = &rest[1..];
                    ANY
                }
                _ if digits > 0 => {
                    let number = rest[..digits].parse().ok()?;
                    rest = &rest[digits..];
                    number
                }
                _ => return None,
            };
            *numbers.get_mut(count)? = number;
            count += 1;

            match rest.strip_prefix('.') {
                Some(next) if next.starts_with(|c: char| c.is_ascii_digit() || matches!(c, 'x' | 'X' | '*')) => {
                    rest = next;
                }
                _ => break,
            }
        }

        // `1.x-dev` stands for every number after the `x`, and only a branch writes `x`.
        if let Some(wild) = numbers[..count].iter().position(|&number| number == ANY) {
            numbers[wild..].fill(ANY);
            if !rest.eq_ignore_ascii_case("-dev") {
                return None;
            }
        }

        if rest.is_empty() {
            return Some(Self { numbers, count, stability: None, suffix: 0 });
        }

        let rest = rest.trim_start_matches(['-', '.', '_']).to_ascii_lowercase();
        let word = &rest[..rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_alphabetic()).len()];
        let stability = match word {
            "dev" => Stability::Dev,
            "alpha" | "a" => Stability::Alpha,
            "beta" | "b" => Stability::Beta,
            "rc" => Stability::Rc,
            "stable" => Stability::Stable,
            "patch" | "pl" | "p" => Stability::Patch,
            _ => return None,
        };
        let suffix = rest[word.len()..].trim_start_matches(['.', '-']);
        let suffix = if suffix.is_empty() { 0 } else { suffix.parse().ok()? };

        Some(Self { numbers, count, stability: Some(stability), suffix })
    }

    fn version(&self) -> Version {
        Version::Release {
            numbers: self.numbers,
            stability: self.stability.unwrap_or(Stability::Stable),
            suffix: self.suffix,
        }
    }

    /// The lowest version a bound written this way takes: every prerelease of its numbers, when it names no stability.
    fn floor(&self) -> Version {
        if self.stability.is_none() { floor(self.numbers) } else { self.version() }
    }
}

impl Version {
    /// The version `text` writes, as `1.2.3`, `v2.0-beta.1`, `1.x-dev` or `dev-main`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.get(..4) {
            Some(prefix) if prefix.eq_ignore_ascii_case("dev-") && text.len() > 4 => {
                Some(Self::Branch(text[4..].to_owned()))
            }
            _ => Written::parse(text).map(|written| written.version()),
        }
    }

    /// A branch is as unfinished as a `-dev` release.
    #[must_use]
    pub fn stability(&self) -> Stability {
        match self {
            Self::Branch(_) => Stability::Dev,
            Self::Release { stability, .. } => *stability,
        }
    }
}

impl Version {
    /// Whether it is a release with no prerelease part.
    #[must_use]
    pub fn is_stable(&self) -> bool {
        matches!(self, Self::Release { stability: Stability::Stable | Stability::Patch, .. })
    }

    /// The version in the four numbers Composer compares, as `1.2.0.0`, `2.0.0.0-RC1` or `dev-main`.
    #[must_use]
    pub fn normalized(&self) -> String {
        let Self::Release { numbers, .. } = self else {
            return self.to_string();
        };
        let four = numbers.map(|number| if number == ANY { 9_999_999 } else { number });
        let written = self.to_string();
        let stability = written.find('-').map_or("", |at| &written[at..]);

        format!("{}.{}.{}.{}{stability}", four[0], four[1], four[2], four[3])
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (numbers, stability, suffix) = match self {
            Self::Branch(name) => return write!(f, "dev-{name}"),
            Self::Release { numbers, stability, suffix } => (numbers, stability, *suffix),
        };

        let [major, minor, patch, build] = *numbers;
        match numbers.iter().position(|&number| number == ANY) {
            Some(wild) => {
                for number in &numbers[..wild] {
                    write!(f, "{number}.")?;
                }
                write!(f, "x")?;
            }
            None if build == 0 => write!(f, "{major}.{minor}.{patch}")?,
            None => write!(f, "{major}.{minor}.{patch}.{build}")?,
        }

        let word = match stability {
            Stability::Dev => "dev",
            Stability::Alpha => "alpha",
            Stability::Beta => "beta",
            Stability::Rc => "RC",
            Stability::Stable => return Ok(()),
            Stability::Patch => "p",
        };
        write!(f, "-{word}")?;
        if suffix > 0 {
            write!(f, "{suffix}")?;
        }

        Ok(())
    }
}

/// The lowest version of `numbers`, below every prerelease of it.
fn floor(numbers: [u64; 4]) -> Version {
    Version::Release { numbers, stability: Stability::Dev, suffix: 0 }
}

/// The first version after every one that shares `numbers` up to `at`.
fn after(mut numbers: [u64; 4], at: usize) -> Version {
    numbers[at] = numbers[at].saturating_add(1);
    numbers[at + 1..].fill(0);

    floor(numbers)
}

/// Every numbered version below `high`: a branch is below no bound.
fn below(high: Version) -> Set {
    Set::between(floor([0; 4]), high)
}

/// The versions one term takes, as `^1.2`, `~1.2`, `1.*`, `>=1.0` or `1.2.3`.
fn term(text: &str) -> Option<Set> {
    // A stability flag as `@beta` chooses among the versions, and takes none out of the range. A commit after `#` names
    // where a branch is, not another version.
    let text = text.split(['@', '#']).next().unwrap_or_default();
    if matches!(text, "*" | "x" | "v*") {
        return Some(Set::full());
    }

    for operator in [">=", "<=", "!=", "<>", "==", ">", "<", "=", "^", "~"] {
        let Some(rest) = text.strip_prefix(operator) else { continue };
        if rest.get(..4).is_some_and(|prefix| prefix.eq_ignore_ascii_case("dev-")) {
            let branch = Set::singleton(Version::parse(rest)?);

            return match operator {
                "=" | "==" => Some(branch),
                "!=" | "<>" => Some(branch.complement()),
                _ => None,
            };
        }

        let written = Written::parse(rest)?;

        return Some(match operator {
            ">=" => Set::higher_than(written.floor()),
            ">" => Set::strictly_higher_than(written.version()),
            "<" => below(written.floor()),
            "<=" => Set::between(floor([0; 4]), written.version()).union(&Set::singleton(written.version())),
            "!=" | "<>" => Set::singleton(written.version()).complement(),
            "=" | "==" => Set::singleton(written.version()),
            "^" => {
                let first = written.numbers[..written.count].iter().position(|&number| number > 0);

                Set::between(written.floor(), after(written.numbers, first.unwrap_or(written.count - 1)))
            }
            _ => Set::between(written.floor(), after(written.numbers, written.count.saturating_sub(2))),
        });
    }

    if let Some(prefix) = text.strip_suffix(".*").or_else(|| text.strip_suffix(".x")) {
        let written = Written::parse(prefix.trim_end_matches(".*").trim_end_matches(".x"))?;

        return Some(Set::between(floor(written.numbers), after(written.numbers, written.count - 1)));
    }

    Version::parse(text).map(Set::singleton)
}

/// The versions between the two ends of `low - high`. An upper end of fewer than three numbers takes all that follows
/// it, so `1.0 - 2.0` takes `2.0.9`.
fn hyphen(low: &str, high: &str) -> Option<Set> {
    let low = Written::parse(low)?;
    let high = Written::parse(high)?;
    let end = if high.count >= 3 || high.stability.is_some() {
        below(high.version()).union(&Set::singleton(high.version()))
    } else {
        below(after(high.numbers, high.count - 1))
    };

    Some(Set::higher_than(low.floor()).intersection(&end))
}

/// The versions `text` takes: `||` or `|` between alternatives, and spaces or commas between the terms that all hold.
/// `None` when `text` is no range.
#[must_use]
pub fn constraint(text: &str) -> Option<Set> {
    let mut any = Set::empty();
    for alternative in text.replace("||", "|").split('|') {
        // `dev-main as 1.0.0` names the version the branch stands in for, and takes the branch.
        let alternative = alternative.split(" as ").next().unwrap_or_default().trim();
        if let Some((low, high)) = alternative.split_once(" - ") {
            any = any.union(&hyphen(low.trim(), high.trim())?);
            continue;
        }

        let mut all: Option<Set> = None;
        let mut operator = String::new();
        for word in alternative.split([' ', ',']).filter(|word| !word.is_empty()) {
            // `>= 1.0` writes one term in two words.
            if word.chars().all(|c| "<>=!^~".contains(c)) {
                operator.push_str(word);
                continue;
            }

            let taken = term(&format!("{operator}{word}"))?;
            operator.clear();
            all = Some(all.map_or_else(|| taken.clone(), |all| all.intersection(&taken)));
        }

        if !operator.is_empty() {
            return None;
        }
        any = any.union(&all?);
    }

    Some(any)
}
