//! What a program's output says about its terminal. The terminal is ours, so ours notes each mode the program turns on,
//! and answers what the program asks about the terminal itself, as tmux does.

use std::fmt::Write;

/// The longest sequence kept back while it could still be one that is noted or answered.
const LONGEST: usize = 64;

/// The answer to `CSI c`: a terminal of the VT220 family that has colors.
const DEVICE: &[u8] = b"\x1b[?62;22c";

/// The modes a program has set, and the start of a sequence its output stopped in.
#[derive(Debug, Default)]
pub struct Modes {
    /// Each `CSI ? n h` or `l`, with whether it was set last, the latest change last.
    private: Vec<(u32, bool)>,
    /// The flags of the extended keys, as `CSI > n u` pushes them and `CSI < u` takes them off.
    keys: Vec<u32>,
    held: Vec<u8>,
}

/// What a piece of output gives: the bytes for whoever shows it, and the answers for the program.
#[derive(Debug, Default)]
pub struct Sorted {
    pub output: Vec<u8>,
    pub answers: Vec<u8>,
}

impl Modes {
    /// Takes the next piece of output. A question that is answered here is left out of it.
    pub fn take(&mut self, piece: &[u8]) -> Sorted {
        let mut sorted = Sorted::default();
        for &byte in piece {
            if byte == 0x1b {
                sorted.output.append(&mut self.held);
                self.held.push(byte);
                continue;
            }
            if self.held.is_empty() {
                sorted.output.push(byte);
                continue;
            }
            self.held.push(byte);
            if self.held.len() == 2 {
                if byte != b'[' {
                    sorted.output.append(&mut self.held);
                }
            } else if (0x40..=0x7e).contains(&byte) {
                if !self.note(&mut sorted.answers) {
                    sorted.output.extend_from_slice(&self.held);
                }
                self.held.clear();
            } else if !(0x20..=0x3f).contains(&byte) || self.held.len() == LONGEST {
                sorted.output.append(&mut self.held);
            }
        }

        sorted
    }

    /// Notes the whole sequence held, and answers whether it was a question answered here.
    fn note(&mut self, answers: &mut Vec<u8>) -> bool {
        let Some((&last, parameters)) = self.held.get(2..).and_then(<[u8]>::split_last) else {
            return false;
        };
        match (parameters, last) {
            (b"" | b"0", b'c') => answers.extend_from_slice(DEVICE),
            (b">" | b">0", b'q') => {
                answers.extend_from_slice(b"\x1bP>|PHP# ");
                answers.extend_from_slice(env!("CARGO_PKG_VERSION").as_bytes());
                answers.extend_from_slice(b"\x1b\\");
            }
            (b"?", b'u') => {
                let flags = self.keys.last().copied().unwrap_or(0);
                answers.extend_from_slice(format!("\x1b[?{flags}u").as_bytes());
            }
            ([b'?', listed @ ..], b'h' | b'l') => {
                for mode in numbers(listed).into_iter().flatten() {
                    self.private.retain(|&(noted, _)| noted != mode);
                    self.private.push((mode, last == b'h'));
                }

                return false;
            }
            ([b'>', listed @ ..], b'u') => {
                self.keys.push(numbers(listed).first().copied().flatten().unwrap_or(0));

                return false;
            }
            ([b'<', listed @ ..], b'u') => {
                let count = numbers(listed).first().copied().flatten().unwrap_or(1);
                self.keys.truncate(self.keys.len().saturating_sub(count as usize));

                return false;
            }
            ([b'=', listed @ ..], b'u') => {
                let listed = numbers(listed);
                let flags = listed.first().copied().flatten().unwrap_or(0);
                let held = self.keys.pop().unwrap_or(0);
                self.keys.push(match listed.get(1).copied().flatten() {
                    Some(2) => held | flags,
                    Some(3) => held & !flags,
                    _ => flags,
                });

                return false;
            }
            _ => return false,
        }

        true
    }

    /// The start of the sequence the last piece stopped in.
    #[must_use]
    pub fn held(&self) -> &[u8] {
        &self.held
    }

    /// The sequences that set a new window as the program set the last one.
    #[must_use]
    pub fn replay(&self) -> Vec<u8> {
        let mut written = String::new();
        for &(mode, set) in &self.private {
            let letter = if set { 'h' } else { 'l' };
            let _ = write!(written, "\x1b[?{mode}{letter}");
        }
        if let Some(&flags) = self.keys.last().filter(|&&flags| flags != 0) {
            let _ = write!(written, "\x1b[>{flags}u");
        }

        written.into_bytes()
    }
}

/// The numbers of a parameter list, `;` between them. One left empty is none.
fn numbers(parameters: &[u8]) -> Vec<Option<u32>> {
    parameters
        .split(|&byte| byte == b';')
        .map(|number| std::str::from_utf8(number).ok().and_then(|number| number.parse().ok()))
        .collect()
}
