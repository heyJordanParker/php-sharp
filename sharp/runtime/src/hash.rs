//! ext/hash: its algorithms, HMAC, PBKDF2 and HKDF. The algorithms are ext/hash's own C, which build.rs compiles, but
//! for MD5 and SHA-2, which crates answer with the CPU's own instructions for them.
//!
//! It also holds `password_hash` and `password_verify` with Argon2id, which compiled code calls.

use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_void;
use std::sync::LazyLock;

use argon2::Argon2;
use argon2::Params;
use argon2::PasswordHasher;
use argon2::PasswordVerifier;
use argon2::Version;
use argon2::password_hash::phc::PasswordHash;
use sha2::Digest;
use sha2::Sha224;
use sha2::Sha256;
use sha2::Sha384;
use sha2::Sha512;
use sha2::Sha512_224;
use sha2::Sha512_256;

use crate::ValueError;
use crate::random::random_bytes;
use crate::string::bin2hex;

/// ext/hash's `php_hash_ops`.
#[repr(C)]
struct Ops {
    algo: *const c_char,
    init: unsafe extern "C" fn(*mut c_void, *mut Table),
    update: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    finish: unsafe extern "C" fn(*mut u8, *mut c_void),
    copy: unsafe extern "C" fn(*const c_void, *const c_void, *mut c_void) -> i32,
    serialize: *const c_void,
    unserialize: *const c_void,
    serialize_spec: *const c_char,
    digest_size: usize,
    block_size: usize,
    context_size: usize,
    is_crypto: u32,
    context_align: usize,
}

// SAFETY: ext/hash defines each table as a constant, and its functions keep what they work on in the context they get.
unsafe impl Sync for Ops {}

/// src/engine/hash.h's `zend_string`, `zval` and `HashTable`.
#[repr(C)]
struct Zstring {
    len: usize,
    val: *const u8,
}

#[repr(C)]
struct Zval {
    kind: i32,
    long: i64,
    text: *mut Zstring,
}

#[repr(C)]
struct Table {
    seed: *mut Zval,
    secret: *mut Zval,
}

/// The most strictly aligned state among the algorithms is XXH3's, at 64 bytes.
#[derive(Clone)]
#[repr(C, align(64))]
struct Block([u8; 64]);

/// One of the `seed` and `secret` options of a call.
pub enum Setting<'option> {
    Int(i64),
    Text(&'option [u8]),
}

/// A crate's digest which takes its data in parts.
trait Parts {
    fn add(&mut self, part: &[u8]);
    fn finished(&self) -> Vec<u8>;
    fn copied(&self) -> Box<dyn Parts>;
}

impl<D> Parts for D
where
    D: Digest + Clone + 'static,
{
    fn add(&mut self, part: &[u8]) {
        Digest::update(self, part);
    }

    fn finished(&self) -> Vec<u8> {
        self.clone().finalize().to_vec()
    }

    fn copied(&self) -> Box<dyn Parts> {
        Box::new(self.clone())
    }
}

fn started<D>() -> Box<dyn Parts>
where
    D: Digest + Clone + 'static,
{
    Box::new(D::new())
}

// The md-5 crate is of another `digest` release than sha2's.
struct Md5(md5::Md5);

impl Parts for Md5 {
    fn add(&mut self, part: &[u8]) {
        md5::Digest::update(&mut self.0, part);
    }

    fn finished(&self) -> Vec<u8> {
        md5::Digest::finalize(self.0.clone()).to_vec()
    }

    fn copied(&self) -> Box<dyn Parts> {
        Box::new(Self(self.0.clone()))
    }
}

fn started_md5() -> Box<dyn Parts> {
    Box::new(Md5(<md5::Md5 as md5::Digest>::new()))
}

/// A digest being made, as PHP's `HashContext` holds one.
pub struct Running(State);

enum State {
    Crate(Box<dyn Parts>),
    Engine(&'static Ops, Vec<Block>),
}

impl Running {
    pub fn update(&mut self, part: &[u8]) {
        match &mut self.0 {
            State::Crate(parts) => parts.add(part),
            // SAFETY: the context was started by these operations, and `part` holds its length.
            State::Engine(ops, context) => unsafe {
                (ops.update)(context.as_mut_ptr().cast(), part.as_ptr(), part.len());
            },
        }
    }

    /// The digest of what it was given.
    #[must_use]
    pub fn finish(self) -> Vec<u8> {
        match self.0 {
            State::Crate(parts) => parts.finished(),
            State::Engine(ops, mut context) => {
                let mut digest = vec![0; ops.digest_size];
                // SAFETY: the context was started, and the digest has the size the table writes.
                unsafe { (ops.finish)(digest.as_mut_ptr(), context.as_mut_ptr().cast()) };

                digest
            }
        }
    }

    /// PHP's `hash_copy` of it, or `None` where the algorithm can't copy it.
    #[must_use]
    pub fn copy(&self) -> Option<Self> {
        match &self.0 {
            State::Crate(parts) => Some(Self(State::Crate(parts.copied()))),
            State::Engine(ops, context) => {
                let mut copy = vec![Block([0; 64]); context.len()];
                let from = context.as_ptr().cast();
                let into = copy.as_mut_ptr().cast();
                // SAFETY: both hold a context of these operations, which PHP copies with them.
                let copied = unsafe { (ops.copy)(std::ptr::from_ref(*ops).cast(), from, into) };

                (copied == 0).then(|| Self(State::Engine(ops, copy)))
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Crate(fn(&[&[u8]]) -> Vec<u8>, fn() -> Box<dyn Parts>, usize),
    Engine(&'static Ops),
}

/// One algorithm of `hash_algos`.
#[derive(Clone, Copy)]
pub struct Algorithm(Kind);

fn digested<D>(parts: &[&[u8]]) -> Vec<u8>
where
    D: Digest,
{
    let mut digest = D::new();
    for part in parts {
        digest.update(part);
    }

    digest.finalize().to_vec()
}

/// The HMAC of the parts by a digest that reads `block` bytes at a time.
fn keyed(block: usize, digest: &dyn Fn(&[&[u8]]) -> Vec<u8>, key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let mut padded = if key.len() > block { digest(&[key]) } else { key.to_vec() };
    padded.resize(block, 0);
    for byte in &mut padded {
        *byte ^= 0x36;
    }
    let mut hashed = vec![padded.as_slice()];
    hashed.extend_from_slice(parts);
    let inner = digest(&hashed);
    for byte in &mut padded {
        *byte ^= 0x36 ^ 0x5c;
    }

    digest(&[&padded, &inner])
}

/// PHP's `hash("sha256", …)`, for code that names the algorithm, so a program links no other one.
#[must_use]
pub fn sha256(data: &[u8]) -> Vec<u8> {
    bin2hex(&digested::<Sha256>(&[data]))
}

/// As [`sha256`], of `sha512`.
#[must_use]
pub fn sha512(data: &[u8]) -> Vec<u8> {
    bin2hex(&digested::<Sha512>(&[data]))
}

/// PHP's `hash_hmac("sha256", …)`, as [`sha256`] is `hash`.
#[must_use]
pub fn hmac_sha256(data: &[u8], key: &[u8]) -> Vec<u8> {
    bin2hex(&keyed(64, &digested::<Sha256>, key, &[data]))
}

/// As [`hmac_sha256`], of `sha512`.
#[must_use]
pub fn hmac_sha512(data: &[u8], key: &[u8]) -> Vec<u8> {
    bin2hex(&keyed(128, &digested::<Sha512>, key, &[data]))
}

fn md5_of(parts: &[&[u8]]) -> Vec<u8> {
    let mut digest = <md5::Md5 as md5::Digest>::new();
    for part in parts {
        md5::Digest::update(&mut digest, part);
    }

    md5::Digest::finalize(digest).to_vec()
}

macro_rules! algorithms {
    ($($before:literal => $first:ident),*; $($name:literal => $symbol:ident),*) => {
        unsafe extern "C" {
            $(static $first: Ops;)*
            $(static $symbol: Ops;)*
        }

        /// The names `hash_algos` answers, in its order.
        #[must_use]
        pub fn algorithms() -> &'static [(&'static str, Algorithm)] {
            static ALGORITHMS: LazyLock<Vec<(&str, Algorithm)>> = LazyLock::new(listed);

            &ALGORITHMS
        }

        fn listed() -> Vec<(&'static str, Algorithm)> {
            let engine = |ops: &'static Ops| Algorithm(Kind::Engine(ops));
            let crated = |of: fn(&[&[u8]]) -> Vec<u8>, start: fn() -> Box<dyn Parts>, block| {
                Algorithm(Kind::Crate(of, start, block))
            };
            // SAFETY: ext/hash defines each table as a constant.
            unsafe {
                let mut algorithms = vec![
                    $(($before, engine(&$first)),)*
                    ("md5", crated(md5_of, started_md5, 64)),
                    ("sha1", engine(&php_hash_sha1_ops)),
                    ("sha224", crated(digested::<Sha224>, started::<Sha224>, 64)),
                    ("sha256", crated(digested::<Sha256>, started::<Sha256>, 64)),
                    ("sha384", crated(digested::<Sha384>, started::<Sha384>, 128)),
                    ("sha512/224", crated(digested::<Sha512_224>, started::<Sha512_224>, 128)),
                    ("sha512/256", crated(digested::<Sha512_256>, started::<Sha512_256>, 128)),
                    ("sha512", crated(digested::<Sha512>, started::<Sha512>, 128)),
                    $(($name, engine(&$symbol)),)*
                ];
                // PHP lists Snefru under a second name, right after its first.
                if let Some(at) = algorithms.iter().position(|&(name, _)| name == "snefru") {
                    algorithms.insert(at + 1, ("snefru256", algorithms[at].1));
                }

                algorithms
            }
        }
    };
}

unsafe extern "C" {
    static php_hash_sha1_ops: Ops;
}

algorithms! {
    "md2" => php_hash_md2_ops,
    "md4" => php_hash_md4_ops;
    "sha3-224" => php_hash_sha3_224_ops,
    "sha3-256" => php_hash_sha3_256_ops,
    "sha3-384" => php_hash_sha3_384_ops,
    "sha3-512" => php_hash_sha3_512_ops,
    "ripemd128" => php_hash_ripemd128_ops,
    "ripemd160" => php_hash_ripemd160_ops,
    "ripemd256" => php_hash_ripemd256_ops,
    "ripemd320" => php_hash_ripemd320_ops,
    "whirlpool" => php_hash_whirlpool_ops,
    "tiger128,3" => php_hash_3tiger128_ops,
    "tiger160,3" => php_hash_3tiger160_ops,
    "tiger192,3" => php_hash_3tiger192_ops,
    "tiger128,4" => php_hash_4tiger128_ops,
    "tiger160,4" => php_hash_4tiger160_ops,
    "tiger192,4" => php_hash_4tiger192_ops,
    "snefru" => php_hash_snefru_ops,
    "gost" => php_hash_gost_ops,
    "gost-crypto" => php_hash_gost_crypto_ops,
    "adler32" => php_hash_adler32_ops,
    "crc32" => php_hash_crc32_ops,
    "crc32b" => php_hash_crc32b_ops,
    "crc32c" => php_hash_crc32c_ops,
    "fnv132" => php_hash_fnv132_ops,
    "fnv1a32" => php_hash_fnv1a32_ops,
    "fnv164" => php_hash_fnv164_ops,
    "fnv1a64" => php_hash_fnv1a64_ops,
    "joaat" => php_hash_joaat_ops,
    "murmur3a" => php_hash_murmur3a_ops,
    "murmur3c" => php_hash_murmur3c_ops,
    "murmur3f" => php_hash_murmur3f_ops,
    "xxh32" => php_hash_xxh32_ops,
    "xxh64" => php_hash_xxh64_ops,
    "xxh3" => php_hash_xxh3_64_ops,
    "xxh128" => php_hash_xxh3_128_ops,
    "haval128,3" => php_hash_3haval128_ops,
    "haval160,3" => php_hash_3haval160_ops,
    "haval192,3" => php_hash_3haval192_ops,
    "haval224,3" => php_hash_3haval224_ops,
    "haval256,3" => php_hash_3haval256_ops,
    "haval128,4" => php_hash_4haval128_ops,
    "haval160,4" => php_hash_4haval160_ops,
    "haval192,4" => php_hash_4haval192_ops,
    "haval224,4" => php_hash_4haval224_ops,
    "haval256,4" => php_hash_4haval256_ops,
    "haval128,5" => php_hash_5haval128_ops,
    "haval160,5" => php_hash_5haval160_ops,
    "haval192,5" => php_hash_5haval192_ops,
    "haval224,5" => php_hash_5haval224_ops,
    "haval256,5" => php_hash_5haval256_ops
}

impl Algorithm {
    /// The algorithm of a name, whatever its case.
    #[must_use]
    pub fn named(name: &[u8]) -> Option<Self> {
        algorithms().iter().find(|(known, _)| name.eq_ignore_ascii_case(known.as_bytes())).map(|(_, found)| *found)
    }

    /// Whether `hash_hmac` takes it.
    #[must_use]
    pub fn cryptographic(self) -> bool {
        match self.0 {
            Kind::Crate(..) => true,
            Kind::Engine(ops) => ops.is_crypto & 1 == 1,
        }
    }

    fn block_size(self) -> usize {
        match self.0 {
            Kind::Crate(.., block) => block,
            Kind::Engine(ops) => ops.block_size,
        }
    }

    /// A digest of this algorithm, given nothing yet.
    ///
    /// # Errors
    ///
    /// Returns what the algorithm throws over its options.
    pub fn start(self, seed: Option<Setting<'_>>, secret: Option<Setting<'_>>) -> Result<Running, String> {
        Ok(match self.0 {
            Kind::Crate(_, start, _) => Running(State::Crate(start())),
            Kind::Engine(ops) => Running(State::Engine(ops, engine_start(ops, seed, secret)?)),
        })
    }

    /// The bytes PHP's HMAC pads its key to.
    #[must_use]
    pub fn block(self) -> usize {
        self.block_size()
    }

    /// The digest of `parts`, one after the other.
    #[must_use]
    pub fn digest(self, parts: &[&[u8]]) -> Vec<u8> {
        match self.0 {
            Kind::Crate(of, ..) => of(parts),
            Kind::Engine(ops) => engine(ops, parts, None, None).unwrap_or_default(),
        }
    }

    /// [`Algorithm::digest`] under the `seed` or `secret` options, which only MurmurHash and xxHash read.
    ///
    /// # Errors
    ///
    /// Returns what the algorithm throws over its options.
    pub fn digest_with(
        self,
        data: &[u8],
        seed: Option<Setting<'_>>,
        secret: Option<Setting<'_>>,
    ) -> Result<Vec<u8>, String> {
        match self.0 {
            Kind::Crate(of, ..) => Ok(of(&[data])),
            Kind::Engine(ops) => engine(ops, &[data], seed, secret),
        }
    }

    /// PHP's `hash_hmac`, in bytes.
    #[must_use]
    pub fn hmac(self, key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
        keyed(self.block_size(), &|parts| self.digest(parts), key, parts)
    }

    /// PHP's `hash_pbkdf2`, `size` bytes of it, or one digest where `size` is 0.
    #[must_use]
    pub fn pbkdf2(self, password: &[u8], salt: &[u8], iterations: i64, size: usize) -> Vec<u8> {
        let mut derived = Vec::with_capacity(size);
        let mut block: u32 = 1;
        loop {
            let mut digest = self.hmac(password, &[salt, &[24, 16, 8, 0].map(|shift| (block >> shift) as u8)]);
            let mut mixed = digest.clone();
            for _ in 1..iterations {
                digest = self.hmac(password, &[&digest]);
                mixed.iter_mut().zip(&digest).for_each(|(into, from)| *into ^= from);
            }
            derived.extend_from_slice(&mixed);
            if derived.len() >= size {
                break;
            }
            block = block.wrapping_add(1);
        }
        if size != 0 {
            derived.truncate(size);
        }

        derived
    }

    /// PHP's `hash_hkdf`, `size` bytes of it, or one digest where `size` is 0.
    #[must_use]
    pub fn hkdf(self, key: &[u8], size: usize, info: &[u8], salt: &[u8]) -> Vec<u8> {
        let extracted = self.hmac(salt, &[key]);
        let size = if size == 0 { extracted.len() } else { size };
        let mut derived = Vec::with_capacity(size);
        let mut digest = Vec::new();
        let mut round: u8 = 1;
        while derived.len() < size {
            digest = self.hmac(&extracted, &[&digest, info, &[round]]);
            derived.extend_from_slice(&digest);
            round = round.wrapping_add(1);
        }
        derived.truncate(size);

        derived
    }

    /// The size of a digest.
    #[must_use]
    pub fn size(self) -> usize {
        match self.0 {
            Kind::Crate(of, ..) => of(&[]).len(),
            Kind::Engine(ops) => ops.digest_size,
        }
    }
}

fn engine(
    ops: &'static Ops,
    parts: &[&[u8]],
    seed: Option<Setting<'_>>,
    secret: Option<Setting<'_>>,
) -> Result<Vec<u8>, String> {
    let mut running = Running(State::Engine(ops, engine_start(ops, seed, secret)?));
    for part in parts {
        running.update(part);
    }

    Ok(running.finish())
}

fn engine_start(ops: &Ops, seed: Option<Setting<'_>>, secret: Option<Setting<'_>>) -> Result<Vec<Block>, String> {
    let mut held_context = vec![Block([0; 64]); ops.context_size.div_ceil(64).max(1)];
    let context = held_context.as_mut_ptr().cast::<c_void>();
    let mut texts = [Zstring { len: 0, val: std::ptr::null() }, Zstring { len: 0, val: std::ptr::null() }];
    let [seed_text, secret_text] = &mut texts;
    let held = |setting: Option<Setting<'_>>, text: &mut Zstring| {
        setting.map(|setting| match setting {
            Setting::Int(long) => Zval { kind: 4, long, text: std::ptr::from_mut(text) },
            Setting::Text(bytes) => {
                *text = Zstring { len: bytes.len(), val: bytes.as_ptr() };
                Zval { kind: 6, long: 0, text: std::ptr::from_mut(text) }
            }
        })
    };
    let (mut seed, mut secret) = (held(seed, seed_text), held(secret, secret_text));
    let pointer = |value: &mut Option<Zval>| value.as_mut().map_or(std::ptr::null_mut(), std::ptr::from_mut);
    let mut table = Table { seed: pointer(&mut seed), secret: pointer(&mut secret) };
    let table = if table.seed.is_null() && table.secret.is_null() { std::ptr::null_mut() } else { &raw mut table };

    // SAFETY: it empties this thread's message.
    unsafe { sharp_hash_clear() };
    // SAFETY: the context is zeroed, of the size and alignment the table asks, and the options outlive the call.
    unsafe { (ops.init)(context, table) };

    thrown().map_or(Ok(held_context), Err)
}

unsafe extern "C" {
    fn sharp_hash_clear();
    fn sharp_hash_message() -> *const c_char;
}

/// What the last algorithm started on this thread threw.
fn thrown() -> Option<String> {
    // SAFETY: it gives the thread's own buffer.
    let message = unsafe { sharp_hash_message() };
    // SAFETY: src/engine/hash.c keeps the message NUL-terminated.
    let message = unsafe { CStr::from_ptr(message) };

    (!message.is_empty()).then(|| message.to_string_lossy().into_owned())
}

/// PHP's `hash`, in hex.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a name no algorithm has.
pub fn hash(algorithm: &[u8], data: &[u8]) -> Result<Vec<u8>, ValueError> {
    Algorithm::named(algorithm)
        .map(|algorithm| bin2hex(&algorithm.digest(&[data])))
        .ok_or(ValueError("hash(): Argument #1 ($algo) must be a valid hashing algorithm"))
}

/// PHP's `md5`: the digest as 32 lowercase hex digits, or its 16 bytes when `binary`.
#[must_use]
pub fn md5(data: &[u8], binary: bool) -> Vec<u8> {
    let digest = md5_of(&[data]);
    if binary { digest } else { bin2hex(&digest) }
}

/// PHP's `hash_equals`: it reads all of `given` whatever the two hold, so its time tells nothing about `known`.
#[must_use]
pub fn hash_equals(known: &[u8], given: &[u8]) -> bool {
    if known.len() != given.len() {
        return false;
    }
    let difference = known.iter().zip(given).fold(0, |difference, (known, given)| difference | (known ^ given));

    std::hint::black_box(difference) == 0
}

/// PHP's `password_hash` with `PASSWORD_ARGON2ID` and its default options: the PHC string of 64 MiB, 4 passes and 1
/// lane, with a random 16-byte salt and a 32-byte hash.
///
/// # Panics
///
/// Panics when the system gives no memory or no random bytes, where PHP throws.
#[must_use]
pub fn password_hash(password: &[u8]) -> String {
    let (Ok(params), Ok(salt)) = (Params::new(64 * 1024, 4, 1, Some(32)), random_bytes(16)) else {
        panic!("password_hash(): PHP's Argon2id options are refused");
    };
    let argon2 = Argon2::new(argon2::Algorithm::Argon2id, Version::V0x13, params);
    let hashed: Result<PasswordHash, _> = argon2.hash_password_with_salt(password, &salt);
    let Ok(hash) = hashed else {
        panic!("password_hash(): Argon2id got no memory");
    };

    hash.to_string()
}

/// PHP's `password_verify` of an Argon2 PHC string: false for any other text. The hash is computed with the options
/// the string names.
#[must_use]
pub fn password_verify(password: &[u8], hash: &[u8]) -> bool {
    std::str::from_utf8(hash)
        .ok()
        .and_then(|hash| PasswordHash::new(hash).ok())
        .is_some_and(|hash| Argon2::default().verify_password(password, &hash).is_ok())
}
