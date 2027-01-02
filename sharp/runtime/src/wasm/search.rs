//! Where a text holds another, in less code than memchr's own search takes, which picks one of several by the lengths and
//! the bytes. Each call looks for the needle's first byte, and from the point where that stood in many places that held no
//! needle, goes on with the search that never looks at a byte many times.

use memchr::arch::all::twoway;
use memchr::memchr_iter;
use memchr::memrchr_iter;

/// How many places with the needle's first byte are looked at one by one.
const TRIES: usize = 64;

/// The first place the needle starts at.
pub(crate) fn find(text: &[u8], needle: &[u8]) -> Option<usize> {
    let Some(&first) = needle.first() else {
        return Some(0);
    };
    let starts = (text.len() + 1).checked_sub(needle.len())?;
    for (tried, at) in memchr_iter(first, &text[..starts]).enumerate() {
        if tried == TRIES {
            return twoway::Finder::new(needle).find(&text[at..], needle).map(|found| at + found);
        }
        if text[at..].starts_with(needle) {
            return Some(at);
        }
    }

    None
}

/// The last place the needle starts at.
pub(crate) fn rfind(text: &[u8], needle: &[u8]) -> Option<usize> {
    let Some(&first) = needle.first() else {
        return Some(text.len());
    };
    let starts = (text.len() + 1).checked_sub(needle.len())?;
    for (tried, at) in memrchr_iter(first, &text[..starts]).enumerate() {
        if tried == TRIES {
            return twoway::FinderRev::new(needle).rfind(&text[..at + needle.len()], needle);
        }
        if text[at..].starts_with(needle) {
            return Some(at);
        }
    }

    None
}

/// Each place the needle, which has a byte, starts at past the end of the one before.
pub(crate) fn find_iter<'text>(text: &'text [u8], needle: &'text [u8]) -> impl Iterator<Item = usize> + Clone + 'text {
    let mut from = 0;

    std::iter::from_fn(move || {
        let place = from + find(text.get(from..)?, needle)?;
        from = place + needle.len().max(1);

        Some(place)
    })
}

/// A needle to look for in several texts.
#[derive(Debug)]
pub(crate) struct Finder<'needle>(&'needle [u8]);

impl<'needle> Finder<'needle> {
    pub(crate) const fn new(needle: &'needle [u8]) -> Self {
        Self(needle)
    }

    pub(crate) fn find(&self, text: &[u8]) -> Option<usize> {
        find(text, self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::Finder;
    use super::find;
    use super::find_iter;
    use super::rfind;

    #[test]
    fn a_needle_is_found_where_memchr_finds_it() {
        let mut state = 7u32;
        let mut next = move |below: u32| {
            state = state.wrapping_mul(48_271).wrapping_add(11);
            (state >> 8) % below
        };
        for round in 0..20_000 {
            // Texts of two letters have many places that start as the needle does.
            let letters = 2 + round / 8_000;
            let mut written = |length: u32| {
                let length = next(length) as usize + 1;

                std::iter::repeat_with(|| b'a' + next(letters) as u8).take(length).collect::<Vec<u8>>()
            };
            let (text, needle) = (written(400), written(12));
            assert_eq!(find(&text, &needle), memchr::memmem::find(&text, &needle));
            assert_eq!(Finder::new(&needle).find(&text), find(&text, &needle));
            assert_eq!(rfind(&text, &needle), memchr::memmem::rfind(&text, &needle));
            let all: Vec<usize> = find_iter(&text, &needle).collect();
            assert_eq!(all, memchr::memmem::find_iter(&text, &needle).collect::<Vec<_>>());
        }
        let text = [b"a".repeat(5_000), b"b".to_vec()].concat();
        let needle = [b"a".repeat(300), b"b".to_vec()].concat();
        assert_eq!((find(&text, &needle), rfind(&text, &needle)), (Some(4_700), Some(4_700)));
        assert_eq!((find(b"", b""), rfind(b"ab", b""), find(b"a", b"ab")), (Some(0), Some(2), None));
    }
}
