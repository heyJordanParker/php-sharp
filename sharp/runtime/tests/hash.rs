use sharp_runtime::ValueError;
use sharp_runtime::hash::hash;
use sharp_runtime::hash::hash_equals;

#[test]
fn hash_writes_sha2_in_hex() {
    assert_eq!(
        hash(b"SHA256", b"abc"),
        Ok(b"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_vec())
    );
    assert_eq!(hash(b"sha512", b"abc").map(|digest| digest.len()), Ok(128));
    assert_eq!(hash(b"md5", b"abc"), Err(ValueError("hash(): only the sha256 and sha512 algorithms are built")));
}

#[test]
fn hash_equals_takes_only_the_same_bytes() {
    assert!(hash_equals(b"abc", b"abc"));
    assert!(!hash_equals(b"abc", b"abx"));
    assert!(!hash_equals(b"abc", b"ab"));
}
