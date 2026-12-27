use sharp_runtime::file::FILE_APPEND;
use sharp_runtime::file::FILE_IGNORE_NEW_LINES;
use sharp_runtime::file::FILE_SKIP_EMPTY_LINES;
use sharp_runtime::file::LOCK_EX;
use sharp_runtime::file::copy;
use sharp_runtime::file::file;
use sharp_runtime::file::file_exists;
use sharp_runtime::file::file_get_contents;
use sharp_runtime::file::file_put_contents;
use sharp_runtime::file::filemtime;
use sharp_runtime::file::fileowner;
use sharp_runtime::file::fileperms;
use sharp_runtime::file::is_link;
use sharp_runtime::file::is_readable;
use sharp_runtime::file::is_writable;
use sharp_runtime::file::mkdir;
use sharp_runtime::file::realpath;
use sharp_runtime::file::rmdir;
use sharp_runtime::file::tempnam;
use sharp_runtime::file::unlink;
use sharp_runtime::mixed::Mixed;

/// What `file_get_contents` answers of the whole file, its warning aside.
fn read(path: &[u8]) -> Option<Vec<u8>> {
    file_get_contents(path, 0, None, &mut |_| {}).ok().flatten()
}

#[test]
fn a_data_address_is_read_as_rfc_2397_writes_it() {
    for (address, held) in [
        (b"data://,hello world".as_slice(), Some(b"hello world".as_slice())),
        (b"data:,A%20brief+note", Some(b"A brief+note")),
        (b"data:;base64,Zm9vYmFy", Some(b"foobar")),
        (b"data:text/plain;charset=US-ASCII,test", Some(b"test")),
        (b"data:;charset=UTF-8,Hello", None),
        (b"data://text/plain;foo,", None),
        (b"data://", None),
    ] {
        assert_eq!(read(address).as_deref(), held, "{}", String::from_utf8_lossy(address));
    }
    let mut said = Vec::new();
    let part = file_get_contents(b"data:,abcdef", -4, Some(2), &mut |why| said.push(why.to_owned()));
    assert_eq!(part.ok().flatten(), Some(b"cd".to_vec()));
    let beyond = file_get_contents(b"data:,ab", -3, None, &mut |why| said.push(why.to_owned()));
    assert_eq!(beyond.ok().flatten(), None);
    assert_eq!(said, ["file_get_contents(): Failed to seek to position -3 in the stream"]);
}

#[test]
fn a_file_is_written_appended_to_read_and_copied() {
    let made = tempnam(b"", b"sharp/test-").unwrap_or_default();
    assert!(made.windows(6).any(|part| part == b"/test-") && file_exists(&made));
    assert_eq!(file_put_contents(&made, b"one", 0), Some(3));
    assert_eq!(file_put_contents(&made, b" two", FILE_APPEND), Some(4));
    assert_eq!(read(&made), Some(b"one two".to_vec()));
    assert_eq!(file_put_contents(&made, b"three", LOCK_EX), Some(5));
    assert!(is_readable(&made) && is_writable(&made));

    let other = [made.as_slice(), b".copy"].concat();
    assert!(copy(&made, &other) && !copy(&made, &made));
    assert_eq!(read(&[b"file://".as_slice(), &other].concat()), Some(b"three".to_vec()));
    assert_eq!(realpath(&other), Some(other.clone()));

    for path in [&made, &other] {
        assert_eq!(std::fs::remove_file(String::from_utf8_lossy(path).as_ref()).map_err(|error| error.kind()), Ok(()));
    }
}

#[test]
fn a_path_that_names_nothing_answers_false() {
    let missing = b"/no/such/file";

    assert!(!file_exists(missing) && !is_readable(missing) && !is_writable(missing) && !copy(missing, b"/tmp/x"));
    assert_eq!(read(missing), None);
    assert_eq!(file_put_contents(missing, b"", 0), None);
    assert_eq!(realpath(missing), None);
    assert_eq!(read(b"/tmp"), Some(Vec::new()));
}

#[test]
fn a_file_is_read_in_lines_as_phps_flags_cut_them() {
    let made = tempnam(b"", b"sharp-lines-").unwrap_or_default();
    let both = FILE_IGNORE_NEW_LINES | FILE_SKIP_EMPTY_LINES;
    let lines = |text: &[u8], flags| {
        assert_eq!(file_put_contents(&made, text, 0), Some(text.len() as i64));
        let read = file(&made, flags, &mut |_| {}).ok().flatten().unwrap_or_default();
        read.iter()
            .map(|(_, line)| match line {
                Mixed::String(line) => String::from_utf8_lossy(&line).into_owned(),
                _ => "not a string".to_owned(),
            })
            .collect::<Vec<_>>()
    };

    assert_eq!(lines(b"", 0), Vec::<String>::new());
    assert_eq!(lines(b"a\r\n\r\nb\r", 0), ["a\r\n", "\r\n", "b\r"]);
    assert_eq!(lines(b"a\r\n\r\nb\r", FILE_IGNORE_NEW_LINES), ["a", "", "b\r"]);
    assert_eq!(lines(b"a\r\n\r\nb\r", both), ["a", "b\r"]);
    assert_eq!(lines(b"a\n\nb", FILE_SKIP_EMPTY_LINES), ["a\n", "\n", "b"]);
    assert_eq!(lines(b"\r\n", both), Vec::<String>::new());
    assert!(file(&made, 8, &mut |_| {}).is_err_and(|error| error.0.ends_with("must be a valid flag value")));
    assert!(unlink(&made, &mut |_| {}) && !file_exists(&made));
}

#[test]
fn a_folder_is_made_and_removed_with_phps_warnings() {
    let root = format!("/tmp/sharp-runtime-folders-{}", std::process::id());
    let inner = format!("{root}/a/b");
    let (root, inner) = (root.as_bytes(), inner.as_bytes());
    let mut warned = Vec::new();
    let mut warn = |message: &str| warned.push(message.to_owned());

    assert!(!mkdir(inner, 0o777, false, &mut warn));
    assert!(mkdir(inner, 0o700, true, &mut warn));
    assert!(!mkdir(inner, 0o777, true, &mut warn));
    assert_eq!(fileperms(inner, &mut warn), Some(0o040_700));
    assert!(fileowner(inner, &mut warn).is_some() && filemtime(inner, &mut warn).is_some_and(|time| time > 0));
    assert!(!is_link(inner) && !is_link(b"/no/such"));
    assert!(!rmdir(root, &mut warn));
    for folder in [inner, &inner[..inner.len() - 2], root] {
        assert!(rmdir(folder, &mut warn));
    }
    assert_eq!(filemtime(root, &mut warn), None);
    assert_eq!(fileperms(b"", &mut warn), None);

    let root = String::from_utf8_lossy(root);
    assert_eq!(
        warned,
        [
            "mkdir(): No such file or directory".to_owned(),
            "mkdir(): File exists".to_owned(),
            format!("rmdir({root}): Directory not empty"),
            format!("filemtime(): stat failed for {root}"),
        ]
    );
}
