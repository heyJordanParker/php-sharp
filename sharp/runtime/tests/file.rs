use sharp_runtime::file::FILE_APPEND;
use sharp_runtime::file::LOCK_EX;
use sharp_runtime::file::copy;
use sharp_runtime::file::file_exists;
use sharp_runtime::file::file_get_contents;
use sharp_runtime::file::file_put_contents;
use sharp_runtime::file::is_readable;
use sharp_runtime::file::is_writable;
use sharp_runtime::file::realpath;
use sharp_runtime::file::tempnam;

#[test]
fn a_file_is_written_appended_to_read_and_copied() {
    let made = tempnam(b"", b"sharp/test-").unwrap_or_default();
    assert!(made.windows(6).any(|part| part == b"/test-") && file_exists(&made));
    assert_eq!(file_put_contents(&made, b"one", 0), Some(3));
    assert_eq!(file_put_contents(&made, b" two", FILE_APPEND), Some(4));
    assert_eq!(file_get_contents(&made), Some(b"one two".to_vec()));
    assert_eq!(file_put_contents(&made, b"three", LOCK_EX), Some(5));
    assert!(is_readable(&made) && is_writable(&made));

    let other = [made.as_slice(), b".copy"].concat();
    assert!(copy(&made, &other) && !copy(&made, &made));
    assert_eq!(file_get_contents(&[b"file://".as_slice(), &other].concat()), Some(b"three".to_vec()));
    assert_eq!(realpath(&other), Some(other.clone()));

    for path in [&made, &other] {
        assert_eq!(std::fs::remove_file(String::from_utf8_lossy(path).as_ref()).map_err(|error| error.kind()), Ok(()));
    }
}

#[test]
fn a_path_that_names_nothing_answers_false() {
    let missing = b"/no/such/file";

    assert!(!file_exists(missing) && !is_readable(missing) && !is_writable(missing) && !copy(missing, b"/tmp/x"));
    assert_eq!(file_get_contents(missing), None);
    assert_eq!(file_put_contents(missing, b"", 0), None);
    assert_eq!(realpath(missing), None);
    assert_eq!(file_get_contents(b"/tmp"), Some(Vec::new()));
}
