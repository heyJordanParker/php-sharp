//! Where a text is in another, in less code than `memchr` has for the longest ones, by the names it has for it.

pub(crate) fn find(text: &[u8], searched: &[u8]) -> Option<usize> {
    let last = text.len().checked_sub(searched.len())?;

    (0..=last).find(|&at| text[at..].starts_with(searched))
}

pub(crate) fn rfind(text: &[u8], searched: &[u8]) -> Option<usize> {
    let last = text.len().checked_sub(searched.len())?;

    (0..=last).rev().find(|&at| text[at..].starts_with(searched))
}

/// Each place of a text in another, none of which overlap.
#[derive(Clone)]
pub(crate) struct Places<'text> {
    text: &'text [u8],
    searched: &'text [u8],
    from: usize,
}

impl Iterator for Places<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        let at = self.from + find(self.text.get(self.from..)?, self.searched)?;
        self.from = at + self.searched.len().max(1);

        Some(at)
    }
}

pub(crate) fn find_iter<'text>(text: &'text [u8], searched: &'text (impl AsRef<[u8]> + ?Sized)) -> Places<'text> {
    Places { text, searched: searched.as_ref(), from: 0 }
}
