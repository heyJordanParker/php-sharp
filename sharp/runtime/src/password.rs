//! PHP's `crypt`, ext/standard/crypt.c, and the bcrypt of its `password_` functions, ext/standard/password.c.

use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_int;
use std::sync::Once;

use md5::Digest as _;
use md5::Md5;
use memchr::memchr;

use crate::ValueError;

unsafe extern "C" {
    fn sharp_php_crypt_blowfish_rn(
        key: *const c_char,
        setting: *const c_char,
        output: *mut c_char,
        size: c_int,
    ) -> *mut c_char;
    fn sharp_php_sha256_crypt_r(
        key: *const c_char,
        salt: *const c_char,
        buffer: *mut c_char,
        size: c_int,
    ) -> *mut c_char;
    fn sharp_php_sha512_crypt_r(
        key: *const c_char,
        salt: *const c_char,
        buffer: *mut c_char,
        size: c_int,
    ) -> *mut c_char;
    fn sharp_des_init();
    fn sharp_des_crypt(password: *const c_char, salt: *const c_char, out: *mut c_char, length: usize) -> c_int;
}

/// `PHP_MAX_SALT_LEN`, past which a salt is cut.
const LONGEST_SALT: usize = 123;

/// The bytes `crypt` writes a hash with.
const ALPHABET: &[u8; 64] = b"./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// The cost `password_hash` takes where no option names one.
pub const BCRYPT_COST: i64 = 12;

/// The bytes before the first NUL.
fn until_nul(bytes: &[u8]) -> &[u8] {
    memchr(0, bytes).map_or(bytes, |end| &bytes[..end])
}

/// PHP's `crypt`: the hash of `password` under `salt`, or `*0`, or `*1` for the salt `*0`.
#[must_use]
pub fn crypt(password: &[u8], salt: &[u8]) -> Vec<u8> {
    let salt = until_nul(&salt[..salt.len().min(LONGEST_SALT)]);

    hashed(until_nul(password), salt)
        .unwrap_or_else(|| if salt.starts_with(b"*0") { b"*1".to_vec() } else { b"*0".to_vec() })
}

/// The hash of a password and a salt that hold no NUL, or `None` where the salt names no hash or is no salt of it.
fn hashed(password: &[u8], salt: &[u8]) -> Option<Vec<u8>> {
    if matches!(salt, [b'*', b'0' | b'1', ..]) {
        return None;
    }
    if let Some(rest) = salt.strip_prefix(b"$1$") {
        return Some(md5_crypt(password, rest));
    }
    let password = [password, b"\0"].concat();
    let ended = [salt, b"\0"].concat();
    let (password, setting) = (password.as_ptr().cast::<c_char>(), ended.as_ptr().cast::<c_char>());
    let mut output = [0 as c_char; LONGEST_SALT + 1];
    let (out, size) = (output.as_mut_ptr(), LONGEST_SALT as c_int);
    let written = match salt {
        // SAFETY: the strings end in a NUL, and `output` holds `size` bytes and one more.
        [b'$', b'6', b'$', ..] => !unsafe { sharp_php_sha512_crypt_r(password, setting, out, size) }.is_null(),
        // SAFETY: as above.
        [b'$', b'5', b'$', ..] => !unsafe { sharp_php_sha256_crypt_r(password, setting, out, size) }.is_null(),
        // SAFETY: as above.
        [b'$', b'2', _, b'$', ..] => !unsafe { sharp_php_crypt_blowfish_rn(password, setting, out, size) }.is_null(),
        [first, second, ..] if *first == b'_' || ALPHABET.contains(first) && ALPHABET.contains(second) => {
            static TABLES: Once = Once::new();
            // SAFETY: it fills the tables, once, before any read of them.
            TABLES.call_once(|| unsafe { sharp_des_init() });
            // SAFETY: as above, and `output` holds the length given.
            let found = unsafe { sharp_des_crypt(password, setting, out, output.len()) };
            found != 0
        }
        _ => false,
    };

    // SAFETY: a hash that was written ends in a NUL within `output`, whose last byte none writes over.
    written.then(|| unsafe { CStr::from_ptr(output.as_ptr()) }.to_bytes().to_vec())
}

/// `crypt`'s `$1$`, FreeBSD's MD5 hash of a password, with the salt that follows its mark.
fn md5_crypt(password: &[u8], salt: &[u8]) -> Vec<u8> {
    let longest = salt.len().min(8);
    let salt = &salt[..salt[..longest].iter().position(|&byte| byte == b'$').unwrap_or(longest)];
    let inner = Md5::new().chain_update(password).chain_update(salt).chain_update(password).finalize();
    let mut outer = Md5::new().chain_update(password).chain_update(b"$1$").chain_update(salt);
    for chunk in password.chunks(16) {
        outer.update(&inner[..chunk.len()]);
    }
    let mut bits = password.len();
    while bits != 0 {
        outer.update(if bits & 1 == 0 { &password[..1] } else { &[0] });
        bits >>= 1;
    }
    let mut digest = outer.finalize();
    for round in 0..1000 {
        let (odd, mut next) = (round & 1 != 0, Md5::new());
        next.update(if odd { password } else { &digest });
        if round % 3 != 0 {
            next.update(salt);
        }
        if round % 7 != 0 {
            next.update(password);
        }
        next.update(if odd { &digest } else { password });
        digest = next.finalize();
    }
    let mut hash = [b"$1$", salt, b"$"].concat();
    let mut write = |mut value: u32, count: usize| {
        for _ in 0..count {
            hash.push(ALPHABET[(value & 63) as usize]);
            value >>= 6;
        }
    };
    let at = |place: usize| u32::from(digest[place]);
    for (high, middle, low) in [(0, 6, 12), (1, 7, 13), (2, 8, 14), (3, 9, 15), (4, 10, 5)] {
        write((at(high) << 16) | (at(middle) << 8) | at(low), 4);
    }
    write(at(11), 2);

    hash
}

/// The cost of a bcrypt hash `password_hash` writes, or `None` for any other text.
#[must_use]
pub fn bcrypt_cost(hash: &[u8]) -> Option<i64> {
    let [b'$', b'2', b'y', b'$', tens @ b'0'..=b'9', ones @ b'0'..=b'9', b'$', ..] = hash else {
        return None;
    };
    let cost = i64::from(tens - b'0') * 10 + i64::from(ones - b'0');

    (hash.len() == 60 && (4..=31).contains(&cost)).then_some(cost)
}

/// PHP's `password_hash` of bcrypt, with a salt drawn from 16 bytes of `random`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a password with a NUL.
pub fn bcrypt(password: &[u8], cost: i64, random: &[u8]) -> Result<Vec<u8>, ValueError> {
    if password.contains(&0) {
        return Err(ValueError("Bcrypt password must not contain null character"));
    }
    // PHP's salt is the first 22 characters of the bytes in base64, with `.` for `+`.
    let salt = crate::base64::base64_encode(random);
    let salt = salt.iter().take(22).map(|&byte| if byte == b'+' { b'.' } else { byte });
    let setting: Vec<u8> = format!("$2y${cost:02}$").into_bytes().into_iter().chain(salt).collect();

    Ok(crypt(password, &setting))
}

/// PHP's `password_verify` of a hash `crypt` writes: whether `password` hashes to it, in the same time either way.
#[must_use]
pub fn verify(password: &[u8], hash: &[u8]) -> bool {
    let written = crypt(password, hash);

    hash.len() >= 13
        && written.len() == hash.len()
        && written.iter().zip(hash).fold(0, |differ, (one, two)| differ | (one ^ two)) == 0
}
