//! Writes a text in which some bytes give way to others, 32 bytes at a time on a CPU with AVX2.

use std::mem::MaybeUninit;

use crate::string::append;
use crate::value::Text;

/// The most bytes that stand for one.
const WORD: usize = 8;

/// The bytes a turn of the wide loop reads.
const BLOCK: usize = 32;

/// What each byte of a text is written as.
pub(crate) struct Escapes {
    /// What stands for each byte, a plain one for itself.
    words: [[u8; WORD]; 256],
    /// How many bytes of its word a byte is written as, and 0 for one the caller writes.
    lengths: [u8; 256],
    /// Whether a byte stands for itself.
    stays: [bool; 256],
    /// For each low half of an ASCII byte, a bit for each high half with which it is no plain byte.
    changed: [u8; 16],
    /// Whether a byte past ASCII gives way. The wide loop then looks at each of them.
    beyond: bool,
}

impl Escapes {
    /// Every byte stands for itself.
    pub(crate) const PLAIN: Self = {
        let mut words = [[0; WORD]; 256];
        let mut byte = 0;
        while byte < 256 {
            words[byte][0] = byte as u8;
            byte += 1;
        }

        Self { words, lengths: [1; 256], stays: [true; 256], changed: [0; 16], beyond: false }
    };

    /// These, with `written` for the `byte`.
    pub(crate) const fn with(mut self, byte: u8, written: &[u8]) -> Self {
        assert!(written.len() <= WORD, "a byte is written as a few");
        let mut word = [0; WORD];
        let mut at = 0;
        while at < written.len() {
            word[at] = written[at];
            at += 1;
        }
        self.words[byte as usize] = word;
        self.lengths[byte as usize] = written.len() as u8;
        self.stays[byte as usize] = false;
        if byte < 0x80 {
            self.changed[(byte & 15) as usize] |= 1 << (byte >> 4);
        } else {
            self.beyond = true;
        }

        self
    }

    /// These, where the caller writes the `byte`.
    pub(crate) const fn left(self, byte: u8) -> Self {
        self.with(byte, b"")
    }

    /// How many bytes at the start of the text stand for themselves.
    #[inline]
    pub(crate) fn run(&self, text: &[u8]) -> usize {
        #[cfg(target_arch = "x86_64")]
        if text.len() >= BLOCK && is_x86_feature_detected!("avx2") {
            // SAFETY: the CPU has AVX2.
            return unsafe { wide::run(self, text) };
        }

        self.run_slowly(text)
    }

    /// [`Escapes::run`] on any CPU.
    fn run_slowly(&self, text: &[u8]) -> usize {
        let stays = |byte: u8| self.stays[usize::from(byte)];
        let (words, _) = text.as_chunks::<8>();
        // Eight are looked up before the loop asks.
        let whole = words.iter().take_while(|word| word.iter().fold(true, |all, &byte| all & stays(byte))).count() * 8;

        whole + text[whole..].iter().take_while(|&&byte| stays(byte)).count()
    }

    /// Writes the bytes of a block or less to `words`, up to the first one left to the caller, and gives what was written
    /// and the place of that one.
    #[inline]
    fn write_run<'words>(
        &self,
        run: &[u8],
        words: &'words mut [MaybeUninit<u8>; BLOCK * WORD],
    ) -> (&'words [u8], Option<usize>) {
        let mut end = 0;
        let mut left = None;
        for (place, &byte) in run.iter().enumerate() {
            let length = usize::from(self.lengths[usize::from(byte)]);
            if length == 0 {
                left = Some(place);
                break;
            }
            let Some(room) = words[end..].first_chunk_mut::<WORD>() else {
                unreachable!("there is room for a word for each byte of a block");
            };
            room.write_copy_of_slice(&self.words[usize::from(byte)]);
            end += length;
        }

        // SAFETY: the words up to `end` are written.
        (unsafe { words[..end].assume_init_ref() }, left)
    }

    /// The text written whole. None of its bytes is left to a caller.
    pub(crate) fn written(&self, text: &[u8]) -> Text {
        if text.len() <= BLOCK {
            return Text::copied(self.write_run(text, &mut [MaybeUninit::uninit(); BLOCK * WORD]).0);
        }
        let mut out = Vec::with_capacity(text.len() + text.len() / 2 + 16);
        self.write(text, &mut out, |_, _| None);

        Text::new(out)
    }

    /// Adds the text to `out`. `other` adds what stands for the bytes at a place of the text whose first one is left to
    /// it, and gives how many of them, at least one, that took, or none to end there. It answers whether the whole text
    /// was added.
    pub(crate) fn write(
        &self,
        text: &[u8],
        out: &mut Vec<u8>,
        mut other: impl FnMut(usize, &mut Vec<u8>) -> Option<usize>,
    ) -> bool {
        // A few bytes are written before a block of them is.
        #[cfg(target_arch = "x86_64")]
        if text.len() >= BLOCK && is_x86_feature_detected!("avx2") {
            // SAFETY: the CPU has AVX2.
            return unsafe { wide::write(self, text, out, &mut other) };
        }

        self.write_slowly(text, out, other)
    }

    /// [`Escapes::write`] on any CPU.
    fn write_slowly(
        &self,
        text: &[u8],
        out: &mut Vec<u8>,
        mut other: impl FnMut(usize, &mut Vec<u8>) -> Option<usize>,
    ) -> bool {
        let long = text.len() > BLOCK;
        let mut at = 0;
        while at < text.len() {
            if long {
                // Most of a long text stands for itself.
                let kept = self.run_slowly(&text[at..]);
                append(out, &text[at..at + kept]);
                at += kept;
            }
            let run = &text[at..text.len().min(at + BLOCK)];
            // The words of a run are written here first, so `out` grows by what they take and no more.
            let mut words = [MaybeUninit::uninit(); BLOCK * WORD];
            let (written, left) = self.write_run(run, &mut words);
            append(out, written);
            at += match left {
                Some(place) => match other(at + place, out) {
                    Some(taken) => place + taken,
                    None => return false,
                },
                None => run.len(),
            };
        }

        true
    }
}

#[cfg(target_arch = "x86_64")]
mod wide {
    use std::arch::x86_64::__m128i;
    use std::arch::x86_64::__m256i;
    use std::arch::x86_64::_mm256_and_si256;
    use std::arch::x86_64::_mm256_broadcastsi128_si256;
    use std::arch::x86_64::_mm256_cmpeq_epi8;
    use std::arch::x86_64::_mm256_movemask_epi8;
    use std::arch::x86_64::_mm256_set1_epi8;
    use std::arch::x86_64::_mm256_setzero_si256;
    use std::arch::x86_64::_mm256_shuffle_epi8;
    use std::arch::x86_64::_mm256_srli_epi16;

    use super::BLOCK;
    use super::Escapes;
    use super::WORD;

    /// A bit for each high half of an ASCII byte, which [`Escapes::changed`] has.
    const HIGH: [u8; 16] = [1, 2, 4, 8, 16, 32, 64, 128, 0, 0, 0, 0, 0, 0, 0, 0];

    /// The room a block may need: a word for each byte, and the bytes past the last run that a copy writes too.
    const ROOM: usize = BLOCK * WORD + BLOCK;

    /// [`Escapes::write`].
    #[target_feature(enable = "avx2")]
    pub(super) fn write(
        escapes: &Escapes,
        text: &[u8],
        out: &mut Vec<u8>,
        other: &mut impl FnMut(usize, &mut Vec<u8>) -> Option<usize>,
    ) -> bool {
        let wide = Wide::of(escapes);
        let mut at = 0;
        // A copy may read a whole block from any place inside one, so another one follows each of these.
        while at + 2 * BLOCK <= text.len() {
            let Some(next) = wide.block(text[at..].as_ptr(), BLOCK, out, |place, out| other(at + place, out)) else {
                return false;
            };
            at += next;
        }
        // The last two are read from a copy that has one after it.
        let mut rest = [0; 3 * BLOCK];
        let (start, left) = (at, text.len() - at);
        rest[..left].copy_from_slice(&text[start..]);
        while at < text.len() {
            let size = (text.len() - at).min(BLOCK);
            let read = rest[at - start..].as_ptr();
            let Some(next) = wide.block(read, size, out, |place, out| other(at + place, out)) else {
                return false;
            };
            at += next;
        }

        true
    }

    /// [`Escapes::run`] of a block at least.
    #[target_feature(enable = "avx2")]
    pub(super) fn run(escapes: &Escapes, text: &[u8]) -> usize {
        let wide = Wide::of(escapes);
        let mut at = 0;
        while at + BLOCK <= text.len() {
            let mut stops = wide.stops(text[at..].as_ptr());
            while stops != 0 {
                let stop = at + stops.trailing_zeros() as usize;
                // Where one byte past ASCII gives way, each of them is looked at.
                if !escapes.stays[usize::from(text[stop])] {
                    return stop;
                }
                stops &= stops - 1;
            }
            at += BLOCK;
        }

        at + escapes.run_slowly(&text[at..])
    }

    struct Wide<'escapes> {
        escapes: &'escapes Escapes,
        changed: __m256i,
        high: __m256i,
        beyond: u32,
    }

    impl<'escapes> Wide<'escapes> {
        #[inline]
        #[target_feature(enable = "avx2")]
        fn of(escapes: &'escapes Escapes) -> Self {
            let twice = |half: &[u8; 16]| {
                // SAFETY: the table is 16 bytes long.
                let half = unsafe { half.as_ptr().cast::<__m128i>().read_unaligned() };

                _mm256_broadcastsi128_si256(half)
            };

            Self {
                escapes,
                changed: twice(&escapes.changed),
                high: twice(&HIGH),
                beyond: if escapes.beyond { u32::MAX } else { 0 },
            }
        }

        /// A bit for each byte of the block at `read` that gives way, or may: where one past ASCII does, each of them.
        #[inline]
        #[target_feature(enable = "avx2")]
        fn stops(&self, read: *const u8) -> u32 {
            // SAFETY: a block starts there.
            let block = unsafe { read.cast::<__m256i>().read_unaligned() };
            // A byte past ASCII finds 0 in the first table, and its high bit says so.
            let low = _mm256_shuffle_epi8(self.changed, block);
            let high = _mm256_and_si256(_mm256_srli_epi16(block, 4), _mm256_set1_epi8(15));
            let high = _mm256_shuffle_epi8(self.high, high);
            let kept = _mm256_cmpeq_epi8(_mm256_and_si256(low, high), _mm256_setzero_si256());
            let past = _mm256_movemask_epi8(block).cast_unsigned() & self.beyond;

            !_mm256_movemask_epi8(kept).cast_unsigned() | past
        }

        /// Adds the `size` bytes at `read`, a block or fewer that a whole one follows, and gives how many that took, which
        /// is more where `other` takes some after them, or none where it ends the walk.
        #[inline]
        #[target_feature(enable = "avx2")]
        fn block(
            &self,
            read: *const u8,
            size: usize,
            out: &mut Vec<u8>,
            mut other: impl FnMut(usize, &mut Vec<u8>) -> Option<usize>,
        ) -> Option<usize> {
            out.reserve(ROOM);
            let inside = u32::MAX >> (BLOCK - size);
            let mut stops = self.stops(read) & inside;
            let mut from = 0;
            while stops != 0 {
                let stop = stops.trailing_zeros() as usize;
                copy(read, from, stop, out);
                // SAFETY: the stop is a place in the block.
                let byte = unsafe { read.add(stop) };
                // SAFETY: as above.
                let byte = usize::from(unsafe { byte.read() });
                let length = usize::from(self.escapes.lengths[byte]);
                if length == 0 {
                    from = stop + other(stop, out)?;
                    out.reserve(ROOM);
                    if from >= size {
                        return Some(from);
                    }
                    stops &= u32::MAX << from;
                    continue;
                }
                let end = out.len();
                // SAFETY: there is room for a word for each byte left of the block.
                let place = unsafe { out.as_mut_ptr().add(end) };
                // SAFETY: as above.
                unsafe { place.cast::<[u8; WORD]>().write_unaligned(self.escapes.words[byte]) };
                // SAFETY: as above.
                unsafe { out.set_len(end + length) };
                from = stop + 1;
                stops &= stops - 1;
            }
            copy(read, from, size, out);

            Some(size)
        }
    }

    /// Adds the bytes from `from` to `to` of the block at `read`, as the first ones of a whole block.
    #[inline]
    #[target_feature(enable = "avx2")]
    fn copy(read: *const u8, from: usize, to: usize, out: &mut Vec<u8>) {
        let end = out.len();
        // SAFETY: `from` is in the block, and another one follows it.
        let bytes = unsafe { read.add(from) }.cast::<[u8; BLOCK]>();
        // SAFETY: there is room for a whole block past what the block's bytes may take.
        let place = unsafe { out.as_mut_ptr().add(end) }.cast::<[u8; BLOCK]>();
        // SAFETY: as above, and the two do not overlap.
        unsafe { place.copy_from_nonoverlapping(bytes.cast(), 1) };
        // SAFETY: the bytes up to `to` are written.
        unsafe { out.set_len(end + to - from) };
    }
}

#[cfg(test)]
mod tests {
    use super::BLOCK;
    use super::Escapes;

    const ESCAPES: Escapes =
        Escapes::PLAIN.with(b'<', b"&lt;").with(b'"', b"&quot;").with(0x7F, b"12345678").left(b'%');

    /// What [`ESCAPES`] write, one byte after another, a `%` and the byte after it as `!`.
    fn slowly(text: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut at = 0;
        while at < text.len() {
            match text[at] {
                b'<' => out.extend_from_slice(b"&lt;"),
                b'"' => out.extend_from_slice(b"&quot;"),
                0x7F => out.extend_from_slice(b"12345678"),
                b'%' => {
                    out.push(b'!');
                    at += 1;
                }
                byte => out.push(byte),
            }
            at += 1;
        }

        out
    }

    #[test]
    fn each_byte_at_each_place_is_written_as_it_is_one_by_one() {
        for length in 0..=(3 * BLOCK + 3) {
            for at in 0..length {
                for byte in [0, b'<', b'"', 0x7F, b'%', b'=', 0x80, 0xFF, b'2', b'\''] {
                    let mut text: Vec<u8> = (0..length).map(|at| b'a' + (at % 26) as u8).collect();
                    text[at] = byte;
                    text[length - 1 - at / 2] = byte;
                    let expected = [b"kept".as_slice(), &slowly(&text)].concat();
                    let other = |at: usize, out: &mut Vec<u8>| {
                        out.push(b'!');
                        Some((text.len() - at).min(2))
                    };
                    let mut out = b"kept".to_vec();
                    assert!(ESCAPES.write(&text, &mut out, other));
                    assert_eq!(out, expected, "{byte} at {at} of {length}");
                    let mut out = b"kept".to_vec();
                    assert!(ESCAPES.write_slowly(&text, &mut out, other));
                    assert_eq!(out, expected, "{byte} at {at} of {length} on any CPU");
                    let kept = text.iter().take_while(|byte| !b"<\"%\x7F".contains(byte)).count();
                    assert_eq!((ESCAPES.run(&text), ESCAPES.run_slowly(&text)), (kept, kept));
                }
            }
        }
    }

    #[test]
    fn a_text_of_bytes_that_all_give_way_is_written_whole() {
        for byte in [0x7F, b'%', b'<'] {
            let text = vec![byte; 1000];
            let mut out = Vec::new();
            assert!(ESCAPES.write(&text, &mut out, |_, out| {
                out.push(b'!');
                Some(2)
            }));
            assert_eq!(out, slowly(&text));
        }
    }

    #[test]
    fn one_byte_past_ascii_gives_way_alone() {
        const ONE: Escapes = Escapes::PLAIN.with(0xC3, b"--");

        for length in 0..130 {
            for at in 0..length {
                let mut text = vec![0xA9; length];
                text[at] = 0xC3;
                assert_eq!((ONE.run(&text), ONE.run_slowly(&text)), (at, at));
                let mut out = Vec::new();
                assert!(ONE.write(&text, &mut out, |_, _| None));
                assert_eq!(out, [&text[..at], b"--", &text[at + 1..]].concat());
            }
        }
    }

    #[test]
    fn the_caller_ends_the_walk() {
        let mut text = vec![b'a'; 200];
        text[70] = b'%';
        assert!(!ESCAPES.write(&text, &mut Vec::new(), |at, _| {
            assert_eq!(at, 70);
            None
        }));
    }

    #[test]
    fn a_byte_past_ascii_gives_way_with_all_of_them() {
        const PAST: Escapes = {
            let mut escapes = Escapes::PLAIN;
            let mut byte = 0x80;
            while byte < 0x100 {
                escapes = escapes.with(byte as u8, b"?");
                byte += 1;
            }
            escapes
        };
        let text: Vec<u8> = (0..1000).map(|at| (at * 7) as u8).collect();
        let mut out = Vec::new();
        assert!(PAST.write(&text, &mut out, |_, _| None));
        let expected: Vec<u8> = text.iter().map(|&byte| if byte < 0x80 { byte } else { b'?' }).collect();
        assert_eq!(out, expected);
    }
}
