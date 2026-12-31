//! The functions whose answers change from call to call or from machine to machine.

use sharp_runtime::ValueError;
use sharp_runtime::clock::hrtime;
use sharp_runtime::clock::time;
use sharp_runtime::file::getcwd;
use sharp_runtime::file::is_file;
use sharp_runtime::network::inet_ntop;
use sharp_runtime::network::inet_pton;
use sharp_runtime::random::random_bytes;

#[test]
fn time_counts_seconds_and_hrtime_nanoseconds_that_never_go_back() {
    // 2026-01-01 and 2100-01-01.
    assert!((1_767_225_600..4_102_444_800).contains(&time()));
    let (first, second) = (hrtime(), hrtime());
    assert!(first > 0 && second >= first);
}

#[test]
fn random_bytes_answers_the_length_it_is_asked_for() {
    assert_eq!(random_bytes(16).map(|bytes| bytes.len()), Ok(16));
    assert_ne!(random_bytes(16), random_bytes(16));
    assert_eq!(random_bytes(0), Err(ValueError("random_bytes(): Argument #1 ($length) must be greater than 0")));
}

#[test]
fn getcwd_and_is_file_read_the_disk() {
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");

    assert!(getcwd().is_some_and(|folder| folder.starts_with(b"/")));
    assert!(is_file(manifest.as_bytes()));
    assert!(is_file(format!("file://{manifest}").as_bytes()));
    for path in [env!("CARGO_MANIFEST_DIR"), "", "/no/such/file", "Cargo.toml\0"] {
        assert!(!is_file(path.as_bytes()), "{path}");
    }
}

#[test]
fn inet_pton_packs_an_address() {
    assert_eq!(inet_pton(b"192.0.2.1"), Ok(Some(vec![192, 0, 2, 1])));
    assert_eq!(inet_pton(b"::1"), Ok(Some([[0; 15].as_slice(), &[1]].concat())));
    assert_eq!(inet_pton(b"192.0.2"), Ok(None));
    assert_eq!(inet_pton(b"hello"), Ok(None));
    assert_eq!(
        inet_pton(b"1.1.1.1\0"),
        Err(ValueError("inet_pton(): Argument #1 ($ip) must not contain any null bytes"))
    );
}

#[test]
fn an_address_of_bytes_is_written_as_text() {
    assert_eq!(inet_ntop(&[127, 0, 0, 1]), Some(b"127.0.0.1".to_vec()));
    assert_eq!(inet_ntop(&[255, 0, 10, 199]), Some(b"255.0.10.199".to_vec()));
    assert_eq!(inet_ntop(b"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01"), Some(b"::1".to_vec()));
    assert_eq!(inet_ntop(b"abc"), None);
}
