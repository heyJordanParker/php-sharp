use sharp_runtime::ValueError;
use sharp_runtime::hash::Algorithm;
use sharp_runtime::hash::algorithms;
use sharp_runtime::hash::hash;
use sharp_runtime::hash::hash_equals;
use sharp_runtime::hash::md5;
use sharp_runtime::hash::password_hash;
use sharp_runtime::hash::password_verify;
use sharp_runtime::string::bin2hex;

#[test]
fn hash_writes_sha2_in_hex() {
    assert_eq!(
        hash(b"SHA256", b"abc"),
        Ok(b"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_vec())
    );
    assert_eq!(hash(b"sha512", b"abc").map(|digest| digest.len()), Ok(128));
    let unknown = ValueError("hash(): Argument #1 ($algo) must be a valid hashing algorithm");
    assert_eq!(hash(b"none", b"abc"), Err(unknown));
}

#[test]
fn hash_equals_takes_only_the_same_bytes() {
    assert!(hash_equals(b"abc", b"abc"));
    assert!(!hash_equals(b"abc", b"abx"));
    assert!(!hash_equals(b"abc", b"ab"));
}

#[test]
fn md5_writes_phps_digest() {
    assert_eq!(md5(b"abc", false), b"900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(md5(b"abc", true).len(), 16);
}

#[test]
fn every_algorithm_of_the_engines_answers_as_php_does() {
    assert_eq!(hash(b"xxh64", b"abc"), Ok(b"44bc2cf5ad770999".to_vec()));
    assert_eq!(hash(b"CRC32B", b"abc"), Ok(b"352441c2".to_vec()));
    assert_eq!(hash(b"sha1", b"abc"), Ok(b"a9993e364706816aba3e25717850c26c9cd0d89d".to_vec()));
    assert_eq!(hash(b"md4", b"abc"), Ok(b"a448017aaf21d8525fc10ae87aa6729d".to_vec()));
    assert_eq!(hash(b"sha3-224", b"").map(|digest| digest.len()), Ok(56));
    assert_eq!(algorithms().len(), 60);
}

#[test]
fn keys_are_derived_as_their_standards_say() {
    let sha1 = Algorithm::named(b"sha1").map(|sha1| sha1.pbkdf2(b"password", b"salt", 2, 20));

    assert_eq!(sha1.map(|key| bin2hex(&key)), Some(b"ea6c014dc72d6f8ccd1ed92ace1d41f0d8de8957".to_vec()));
}

/// Apps hold hashes PHP's `password_hash` wrote, so a native program verifies them, and its own have the same form.
#[test]
fn password_verify_reads_the_engine_s_argon2id_hashes() {
    let written = b"$argon2id$v=19$m=65536,t=4,p=1$iwUtQdhFRHmIMoSyX5dwWA$wNYJqzdBVHo9aPs6bwaFzuo3iWlNNj41t6yp0QHolVk";

    assert!(password_verify("\"hunter2/é\"".as_bytes(), written));
    assert!(!password_verify(b"\"hunter3\"", written));
    assert!(!password_verify(b"\"hunter2\"", b"plain text"));

    let own = password_hash(b"4821");
    assert!(own.starts_with("$argon2id$v=19$m=65536,t=4,p=1$"), "{own}");
    assert!(password_verify(b"4821", own.as_bytes()));
}

/// `secret` as Laravel 13's `BcryptHasher` and `Argon2IdHasher` hash it.
#[test]
fn password_verify_takes_a_bcrypt_and_an_argon2id_hash() {
    for hash in [
        "$2y$12$gOK8uHIDKx8HssUGqufvyOzY.r3NU4c76.eMxpYIJ5rKVYOFVYvJu",
        "$argon2id$v=19$m=1024,t=2,p=2$QVdqQmZjczg1L1BiVGlxLw$KmbqqjoM6W39f8XTc7jf0pc68Om2rfQptpv/pBK8DBw",
    ] {
        assert!(password_verify(b"secret", hash.as_bytes()), "{hash}");
        assert!(!password_verify(b"wrong", hash.as_bytes()), "{hash}");
    }
}
