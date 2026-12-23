//! The addresses with no quoted text that `FILTER_VALIDATE_EMAIL` takes without `FILTER_FLAG_EMAIL_UNICODE`: those
//! ext/filter's pattern matches, read here by hand.
//!
//! An address with a `"` goes to the pattern itself. There it can take more steps than PCRE2 allows, which PHP answers
//! with false, and a reader by hand would answer true.

use crate::filter::ipv4;

pub(crate) fn is_email(address: &[u8]) -> bool {
    // With no quoted text the pattern's two lookaheads leave 254 bytes, 64 of them before the `@`.
    if address.len() > 254 {
        return false;
    }
    let Some(at) = address.iter().position(|&byte| byte == b'@') else {
        return false;
    };

    at <= 64 && address[..at].split(|&byte| byte == b'.').all(is_atom) && domain(&address[at + 1..])
}

fn is_atom(word: &[u8]) -> bool {
    !word.is_empty() && word.iter().all(|&byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~".contains(&byte))
}

/// A name of two or more labels, or an address between brackets.
fn domain(domain: &[u8]) -> bool {
    if let [b'[', literal @ .., b']'] = domain {
        return address_literal(literal);
    }
    let mut labels = 0;
    let mut letter = false;
    for label in domain.split(|&byte| byte == b'.') {
        let (Some(&first), Some(&last)) = (label.first(), label.last()) else {
            return false;
        };
        if label.len() > 63
            || first == b'-'
            || last == b'-'
            || !label.iter().all(|&byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return false;
        }
        labels += 1;
        letter = first.is_ascii_alphabetic();
    }

    labels > 1 && letter
}

/// An IPv4 address, or an IPv6 one after `IPv6:`, which may end in an IPv4 one.
fn address_literal(literal: &[u8]) -> bool {
    let Some((_, address)) = literal.split_at_checked(5).filter(|(tag, _)| tag.eq_ignore_ascii_case(b"IPv6:")) else {
        return ipv4(literal);
    };
    let Some(colon) = address.iter().rposition(|&byte| byte == b':') else {
        return false;
    };
    let (before, after) = address.split_at(colon + 1);
    if ipv4(after) {
        // Six groups, or fewer around a `::`, each with its `:`.
        return match compressed(before) {
            Some((left, right)) => {
                let right = match right {
                    [] => Some(0),
                    [rest @ .., b':'] => groups(rest).filter(|&count| count > 0),
                    _ => None,
                };
                groups(left).zip(right).is_some_and(|(left, right)| left <= 4 && right <= 4 && left + right <= 4)
            }
            None => groups(&before[..colon]) == Some(6),
        };
    }

    match compressed(address) {
        Some((left, right)) => {
            groups(left).zip(groups(right)).is_some_and(|(left, right)| left <= 6 && right <= 6 && left + right <= 6)
        }
        None => groups(address) == Some(8),
    }
}

/// The two sides of the first `::`.
fn compressed(address: &[u8]) -> Option<(&[u8], &[u8])> {
    let at = address.windows(2).position(|pair| pair == b"::")?;

    Some((&address[..at], &address[at + 2..]))
}

/// How many groups of one to four hex digits `text` is, with a `:` between them.
fn groups(text: &[u8]) -> Option<usize> {
    if text.is_empty() {
        return Some(0);
    }

    text.split(|&byte| byte == b':').try_fold(0, |count, group| {
        ((1..=4).contains(&group.len()) && group.iter().all(u8::is_ascii_hexdigit)).then_some(count + 1)
    })
}
