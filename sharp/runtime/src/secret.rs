//! The stored text of a `Secret`, spec section 24.
//!
//! It is the unpadded base64url of the key's id length as one byte, that id, a random 24-byte nonce and the
//! XChaCha20-Poly1305 encryption of the value's stored text, with the name of the field that holds the `Secret` as the
//! additional data, so it decrypts in that field alone.

use std::ffi::c_void;

use chacha20::R20;
use chacha20::hchacha;
use ring::aead::Aad;
use ring::aead::CHACHA20_POLY1305;
use ring::aead::LessSafeKey;
use ring::aead::Nonce;
use ring::aead::UnboundKey;

use crate::random::random_bytes;

const KEY: usize = 32;
const NONCE: usize = 24;

/// Why a `Secret` was not encrypted or decrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// `SHARP_KEYS` is not set.
    Unset,
    /// The entry of `SHARP_KEYS` at this place, counted from 1, is no key.
    Malformed(u32),
    /// The `Secret` stands outside a field.
    Outside,
    /// The system gave no random bytes for the nonce.
    Random,
    /// No key of `SHARP_KEYS` decrypts the text for the field.
    Unreadable,
}

impl Refusal {
    /// The message the engine throws with. Compiled code names the field of an `Unreadable` itself.
    #[must_use]
    pub fn message(self) -> String {
        match self {
            Refusal::Unset => "a Secret is encrypted with the keys in SHARP_KEYS, which is not set. Generate a key \
                               with `sharp new key`."
                .to_owned(),
            Refusal::Malformed(entry) => format!("SHARP_KEYS: entry {entry} is not `<id>:<base64 of 32 bytes>`"),
            Refusal::Outside => {
                "`serialize` writes the stored form of Sharp.Security.Secret, the fields `Json.encode` \
                                 writes, and a Secret is stored only in a field of a class or struct, whose name its \
                                 encryption is bound to."
                    .to_owned()
            }
            Refusal::Random => "random_bytes(): the system gives no random bytes".to_owned(),
            Refusal::Unreadable => "the encrypted text is not one SHARP_KEYS decrypts".to_owned(),
        }
    }
}

struct Ring {
    id: Vec<u8>,
    key: [u8; KEY],
}

/// The key of `SHARP_KEYS` whose id is `id`, or with none its newest.
fn key(id: Option<&[u8]>) -> Result<Ring, Refusal> {
    let ring = crate::process::getenv(b"SHARP_KEYS");
    let ring = ring.filter(|ring| !ring.is_empty()).ok_or(Refusal::Unset)?;
    for (number, entry) in (1..).zip(ring.split(|&byte| byte == b',')) {
        let malformed = Refusal::Malformed(number);
        let colon = entry.iter().position(|&byte| byte == b':').filter(|colon| (1..=255).contains(colon));
        let (name, encoded) = colon.map(|colon| entry.split_at(colon)).ok_or(malformed)?;
        let decoded = encoded.get(1..).and_then(|encoded| base64_simd::forgiving_decode_to_vec(encoded).ok());
        let key = decoded.and_then(|key| <[u8; KEY]>::try_from(key).ok()).ok_or(malformed)?;
        if id.is_none_or(|id| id == name) {
            return Ok(Ring { id: name.to_vec(), key });
        }
    }

    Err(Refusal::Unreadable)
}

/// The stored text of a `Secret` whose value's stored text is `text`, in the field `field`, under the newest key.
///
/// # Errors
///
/// Returns why the key ring gives no key.
///
/// # Panics
///
/// Panics when the system gives no random bytes, where PHP throws.
pub fn encrypt(text: &[u8], field: &[u8]) -> Result<Vec<u8>, Refusal> {
    // SAFETY: it gives the static below, or none.
    let encrypts = unsafe { sharp_secrets().cast::<Encrypts>().as_ref() };

    encrypts.map_or(Err(Refusal::Outside), |encrypts| encrypts(text, field))
}

type Encrypts = fn(&[u8], &[u8]) -> Result<Vec<u8>, Refusal>;

/// What engine/parts.c gives. A program with no `Secret` links none of it.
#[unsafe(export_name = "sharp_every_secret")]
static EVERY_SECRET: Encrypts = encrypted;

/// What wasm.rs gives in place of engine/parts.c.
#[cfg(target_arch = "wasm32")]
pub(crate) fn every_secret_here() -> *const c_void {
    (&raw const EVERY_SECRET).cast()
}

unsafe extern "C" {
    safe fn sharp_secrets() -> *const c_void;
}

fn encrypted(text: &[u8], field: &[u8]) -> Result<Vec<u8>, Refusal> {
    let ring = key(None)?;
    let length = u8::try_from(ring.id.len()).map_err(|_| Refusal::Malformed(1))?;
    let Ok(Ok(nonce)) = random_bytes(24).map(<[u8; NONCE]>::try_from) else {
        return Err(Refusal::Random);
    };
    let sealed = seal(&ring.key, &nonce, text, field);
    let bytes = [&[length], ring.id.as_slice(), &nonce, &sealed].concat();

    Ok(base64_simd::URL_SAFE_NO_PAD.encode_to_string(bytes).into_bytes())
}

/// `XChaCha20-Poly1305` of one nonce: ring's `ChaCha20-Poly1305`, under the key `HChaCha20` makes of the nonce's first
/// 16 bytes, with the 8 others as the end of its nonce.
fn cipher(key: &[u8; KEY], nonce: &[u8; NONCE]) -> (LessSafeKey, Nonce) {
    let [head @ .., a, b, c, d, e, f, g, h] = *nonce;
    let subkey = hchacha::<R20>(&(*key).into(), &head.into());
    let Ok(subkey) = UnboundKey::new(&CHACHA20_POLY1305, &subkey) else {
        unreachable!("HChaCha20 makes 32 bytes, which is the length of a key");
    };

    (LessSafeKey::new(subkey), Nonce::assume_unique_for_key([0, 0, 0, 0, a, b, c, d, e, f, g, h]))
}

/// `sodium_crypto_aead_xchacha20poly1305_ietf_encrypt` of `text`, with `field` as the additional data.
///
/// # Panics
///
/// Panics for a text over 256 GB, where PHP throws.
#[must_use]
pub fn seal(key: &[u8; KEY], nonce: &[u8; NONCE], text: &[u8], field: &[u8]) -> Vec<u8> {
    let (cipher, nonce) = cipher(key, nonce);
    let mut sealed = Vec::with_capacity(text.len() + CHACHA20_POLY1305.tag_len());
    sealed.extend_from_slice(text);
    let Ok(()) = cipher.seal_in_place_append_tag(nonce, Aad::from(field), &mut sealed) else {
        panic!("sodium_crypto_aead_xchacha20poly1305_ietf_encrypt(): the text is too long");
    };

    sealed
}

/// `sodium_crypto_aead_xchacha20poly1305_ietf_decrypt` of `sealed`, or none where the key, the nonce or `field` is not
/// the one it was encrypted with.
#[must_use]
pub fn open(key: &[u8; KEY], nonce: &[u8; NONCE], sealed: &[u8], field: &[u8]) -> Option<Vec<u8>> {
    let (cipher, nonce) = cipher(key, nonce);
    let mut opened = sealed.to_vec();
    let length = cipher.open_in_place(nonce, Aad::from(field), &mut opened).ok()?.len();
    opened.truncate(length);

    Some(opened)
}

/// The value's stored text the stored text `stored` of the field `field` holds.
///
/// # Errors
///
/// Returns why no key of the ring decrypts it.
pub fn decrypt(stored: &[u8], field: &[u8]) -> Result<Vec<u8>, Refusal> {
    let standard: Vec<u8> = stored
        .iter()
        .map(|&byte| match byte {
            b'-' => b'+',
            b'_' => b'/',
            byte => byte,
        })
        .collect();
    let payload = base64_simd::forgiving_decode_to_vec(&standard).map_err(|_| Refusal::Unreadable)?;
    let (&length, rest) = payload.split_first().ok_or(Refusal::Unreadable)?;
    let (id, rest) = rest.split_at_checked(usize::from(length)).ok_or(Refusal::Unreadable)?;
    let (nonce, sealed) = rest.split_first_chunk::<NONCE>().ok_or(Refusal::Unreadable)?;
    if sealed.is_empty() {
        return Err(Refusal::Unreadable);
    }
    let ring = key(Some(id))?;

    open(&ring.key, nonce, sealed, field).ok_or(Refusal::Unreadable)
}
