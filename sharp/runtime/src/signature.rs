//! The public-key signatures of JSON Web Signature, by ring.
//!
//! They are RS256 and ES256 of RFC 7518, and the Ed25519 of RFC 8037's EdDSA. Each key is checked once as it is read, and
//! ring checks it again as it is used.

use std::mem::ManuallyDrop;

use ring::rand::SystemRandom;
use ring::signature::ECDSA_P256_SHA256_FIXED;
use ring::signature::ECDSA_P256_SHA256_FIXED_SIGNING;
use ring::signature::ED25519;
use ring::signature::EcdsaKeyPair;
use ring::signature::Ed25519KeyPair;
use ring::signature::RSA_PKCS1_2048_8192_SHA256;
use ring::signature::RSA_PKCS1_SHA256;
use ring::signature::RsaKeyPair;
use ring::signature::UnparsedPublicKey;
use ring::signature::VerificationAlgorithm;

use crate::value::Text;

type Taken = ManuallyDrop<Text>;

const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
const SEQUENCE: u8 = 0x30;

/// The first byte of an elliptic curve's point whose two coordinates follow it whole.
const UNCOMPRESSED: u8 = 4;

/// What a key signs with, by the name a token's `alg` gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    Rs256,
    Es256,
    EdDsa,
}

impl Algorithm {
    #[must_use]
    pub fn named(name: &[u8]) -> Option<Self> {
        match name {
            b"RS256" => Some(Self::Rs256),
            b"ES256" => Some(Self::Es256),
            b"EdDSA" => Some(Self::EdDsa),
            _ => None,
        }
    }

    /// What the DER of a public key of it names the key's algorithm by: rsaEncryption, id-ecPublicKey on prime256v1,
    /// or id-Ed25519.
    const fn identifier(self) -> &'static [u8] {
        match self {
            Self::Rs256 => b"\x06\x09\x2a\x86\x48\x86\xf7\x0d\x01\x01\x01\x05\x00",
            Self::Es256 => b"\x06\x07\x2a\x86\x48\xce\x3d\x02\x01\x06\x08\x2a\x86\x48\xce\x3d\x03\x01\x07",
            Self::EdDsa => b"\x06\x03\x2b\x65\x70",
        }
    }
}

enum Pair {
    Rsa(Box<RsaKeyPair>),
    Ecdsa(EcdsaKeyPair),
    Ed25519(Ed25519KeyPair),
}

impl Pair {
    fn read(algorithm: Algorithm, der: &[u8], random: &SystemRandom) -> Option<Self> {
        match algorithm {
            Algorithm::Rs256 => {
                let pair = RsaKeyPair::from_pkcs8(der).or_else(|_| RsaKeyPair::from_der(der));

                pair.ok().map(|pair| Self::Rsa(Box::new(pair)))
            }
            Algorithm::Es256 => {
                EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, der, random).ok().map(Self::Ecdsa)
            }
            // OpenSSL writes the private key alone, whose public key ring then computes.
            Algorithm::EdDsa => Ed25519KeyPair::from_pkcs8_maybe_unchecked(der).ok().map(Self::Ed25519),
        }
    }
}

/// The DER of the private key the PEM text `pem` holds, or none where `algorithm` doesn't sign with it: PKCS#8, or for
/// RSA also PKCS#1. An RSA key has 2048 to 4096 bits.
#[must_use]
pub fn signing_key(algorithm: Algorithm, pem: &[u8]) -> Option<Vec<u8>> {
    let (label, der) = pem_block(pem)?;
    let fits = label == b"PRIVATE KEY" || (label == b"RSA PRIVATE KEY" && algorithm == Algorithm::Rs256);

    (fits && Pair::read(algorithm, &der, &SystemRandom::new()).is_some()).then_some(der)
}

/// The signature of `message` under `key`, which [`signing_key`] gave, or none where the system gives no random bytes.
#[must_use]
pub fn sign(algorithm: Algorithm, key: &[u8], message: &[u8]) -> Option<Vec<u8>> {
    let random = SystemRandom::new();
    match Pair::read(algorithm, key, &random)? {
        Pair::Rsa(pair) => {
            let mut signature = vec![0; pair.public().modulus_len()];
            pair.sign(&RSA_PKCS1_SHA256, &random, message, &mut signature).ok()?;

            Some(signature)
        }
        Pair::Ecdsa(pair) => pair.sign(&random, message).ok().map(|signature| signature.as_ref().to_vec()),
        Pair::Ed25519(pair) => Some(pair.sign(message).as_ref().to_vec()),
    }
}

/// The public key the PEM text `pem` holds, as [`verify`] takes it, or none where `algorithm` doesn't verify with it.
/// An RSA key has 2048 to 8192 bits.
#[must_use]
pub fn verifying_key(algorithm: Algorithm, pem: &[u8]) -> Option<Vec<u8>> {
    let (label, der) = pem_block(pem)?;
    let key = match label {
        b"PUBLIC KEY" => subject_public_key(algorithm, &der)?.to_vec(),
        b"RSA PUBLIC KEY" if algorithm == Algorithm::Rs256 => der,
        _ => return None,
    };
    let verifies = match algorithm {
        Algorithm::Rs256 => is_rsa_key(&key),
        Algorithm::Es256 => key.len() == 65 && key.first() == Some(&UNCOMPRESSED),
        Algorithm::EdDsa => key.len() == 32,
    };

    verifies.then_some(key)
}

/// The RSA public key of `modulus` and `exponent`, as a JSON Web Key holds them, as [`verifying_key`] gives one.
#[must_use]
pub fn rsa_verifying_key(modulus: &[u8], exponent: &[u8]) -> Option<Vec<u8>> {
    let key = element(SEQUENCE, &[integer(modulus), integer(exponent)].concat());

    is_rsa_key(&key).then_some(key)
}

/// Whether `signature` is one of `message` by the private key of `key`, which [`verifying_key`] or
/// [`rsa_verifying_key`] gave.
#[must_use]
pub fn verify(algorithm: Algorithm, key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let verification: &'static dyn VerificationAlgorithm = match algorithm {
        Algorithm::Rs256 => &RSA_PKCS1_2048_8192_SHA256,
        Algorithm::Es256 => &ECDSA_P256_SHA256_FIXED,
        Algorithm::EdDsa => &ED25519,
    };

    UnparsedPublicKey::new(verification, key).verify(message, signature).is_ok()
}

/// The label and the bytes of the first block of `pem`, RFC 7468.
fn pem_block(pem: &[u8]) -> Option<(&[u8], Vec<u8>)> {
    let (_, after) = split(pem, b"-----BEGIN ")?;
    let (label, after) = split(after, b"-----")?;
    let (body, after) = split(after, b"-----END ")?;
    let (ended, _) = split(after, b"-----")?;
    let encoded: Vec<u8> = body.iter().copied().filter(|byte| !byte.is_ascii_whitespace()).collect();
    let der = base64_simd::STANDARD.decode_to_vec(encoded).ok()?;

    (ended == label).then_some((label, der))
}

/// What stands before and after the first `mark` of `text`.
fn split<'text>(text: &'text [u8], mark: &[u8]) -> Option<(&'text [u8], &'text [u8])> {
    let at = memchr::memmem::find(text, mark)?;

    Some((text.get(..at)?, text.get(at + mark.len()..)?))
}

/// The key a `SubjectPublicKeyInfo` holds, RFC 5280, where it is one of `algorithm`.
fn subject_public_key(algorithm: Algorithm, der: &[u8]) -> Option<&[u8]> {
    let (info, rest) = read(SEQUENCE, der)?;
    let (identifier, bits) = read(SEQUENCE, info)?;
    let (bits, after) = read(BIT_STRING, bits)?;
    // The first byte counts the bits the last one leaves unused, and a key leaves none.
    let (0, key) = bits.split_first()? else { return None };

    (rest.is_empty() && after.is_empty() && identifier == algorithm.identifier()).then_some(key)
}

/// Whether `der` is an `RSAPublicKey`, RFC 8017, of a size and an exponent ring verifies with.
fn is_rsa_key(der: &[u8]) -> bool {
    let numbers = || {
        let (key, rest) = read(SEQUENCE, der)?;
        let (modulus, exponent) = read(INTEGER, key)?;
        let (exponent, after) = read(INTEGER, exponent)?;

        (rest.is_empty() && after.is_empty()).then_some((magnitude(modulus), magnitude(exponent)))
    };

    numbers().is_some_and(|(modulus, exponent)| {
        (2048..=8192).contains(&bit_length(modulus))
            && (2..=33).contains(&bit_length(exponent))
            && exponent.last().is_some_and(|last| last % 2 == 1)
    })
}

/// The bytes of a number with no zero before them.
fn magnitude(number: &[u8]) -> &[u8] {
    let zeros = number.iter().take_while(|&&byte| byte == 0).count();

    number.get(zeros..).unwrap_or_default()
}

fn bit_length(magnitude: &[u8]) -> usize {
    magnitude.first().map_or(0, |first| magnitude.len() * 8 - first.leading_zeros() as usize)
}

/// What the DER element at the start of `der` holds, where `tag` is its tag, and what follows it.
fn read(tag: u8, der: &[u8]) -> Option<(&[u8], &[u8])> {
    let (&found, after) = der.split_first()?;
    let (&first, after) = after.split_first()?;
    // A length of 128 or more follows the count of its bytes.
    let (length, after) = match first {
        0..=0x7f => (usize::from(first), after),
        0x81 | 0x82 => {
            let (length, after) = after.split_at_checked(usize::from(first & 0x7f))?;

            (length.iter().fold(0, |length, &byte| (length << 8) | usize::from(byte)), after)
        }
        _ => return None,
    };

    (found == tag).then(|| after.split_at_checked(length)).flatten()
}

/// The DER element of `tag` that holds `content`, of fewer than 65,536 bytes.
fn element(tag: u8, content: &[u8]) -> Vec<u8> {
    let length = content.len();
    let mut der = vec![tag];
    match length {
        0..=0x7f => der.push(length as u8),
        0x80..=0xff => der.extend([0x81, length as u8]),
        _ => der.extend([0x82, (length >> 8) as u8, length as u8]),
    }
    der.extend(content);

    der
}

/// The DER of the whole number whose bytes are `number`.
fn integer(number: &[u8]) -> Vec<u8> {
    let magnitude = magnitude(number);
    // A first bit that is set would make the number negative.
    let sign: &[u8] = if magnitude.first().is_none_or(|first| *first > 0x7f) { &[0] } else { &[] };

    element(INTEGER, &[sign, magnitude].concat())
}

/// `Internal.signingKey`: as [`signing_key`].
#[unsafe(no_mangle)]
pub extern "C" fn sharp_signing_key(algorithm: Taken, pem: Taken) -> Option<Text> {
    signing_key(Algorithm::named(&algorithm)?, &pem).map(Text::new)
}

/// `Internal.sign`: as [`sign`].
#[unsafe(no_mangle)]
pub extern "C" fn sharp_sign(algorithm: Taken, key: Taken, message: Taken) -> Option<Text> {
    sign(Algorithm::named(&algorithm)?, &key, &message).map(Text::new)
}

/// `Internal.verifyingKey`: as [`verifying_key`].
#[unsafe(no_mangle)]
pub extern "C" fn sharp_verifying_key(algorithm: Taken, pem: Taken) -> Option<Text> {
    verifying_key(Algorithm::named(&algorithm)?, &pem).map(Text::new)
}

/// `Internal.rsaVerifyingKey`: as [`rsa_verifying_key`].
#[unsafe(no_mangle)]
pub extern "C" fn sharp_rsa_verifying_key(modulus: Taken, exponent: Taken) -> Option<Text> {
    rsa_verifying_key(&modulus, &exponent).map(Text::new)
}

/// `Internal.verifySignature`: as [`verify`].
#[unsafe(no_mangle)]
pub extern "C" fn sharp_verify_signature(algorithm: Taken, key: Taken, message: Taken, signature: Taken) -> bool {
    Algorithm::named(&algorithm).is_some_and(|algorithm| verify(algorithm, &key, &message, &signature))
}
