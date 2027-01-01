//! C's classes of a byte in the locale `C.UTF-8`, which are ASCII's.

pub(crate) const fn is_alpha(byte: u8) -> bool {
    byte.is_ascii_alphabetic()
}

pub(crate) const fn is_cntrl(byte: u8) -> bool {
    byte.is_ascii_control()
}

pub(crate) const fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | 9..=13)
}
