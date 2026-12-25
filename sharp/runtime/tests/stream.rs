use sharp_runtime::child::proc_open;
use sharp_runtime::stream::fopen;
use sharp_runtime::stream::tmpfile;

#[test]
fn a_temporary_file_reads_back_what_was_written() {
    let Some(mut file) = tmpfile() else {
        panic!("a temporary file opens");
    };
    assert_eq!(file.fwrite(b"one\ntwo\nthree"), Some(13));
    assert!(file.rewind());
    assert_eq!(file.fgets(), Some(b"one\n".to_vec()));
    assert_eq!(file.fread(2), b"tw");
    assert!(!file.feof());
    assert_eq!(file.stream_get_contents(), b"o\nthree");
    assert!(file.feof());
    assert_eq!(file.fgets(), None);
    assert!(file.rewind());
    assert_eq!(file.stream_get_contents(), b"one\ntwo\nthree");
}

#[test]
fn fgets_reads_lines_longer_than_a_chunk() {
    let Some(mut file) = tmpfile() else {
        panic!("a temporary file opens");
    };
    let line = [vec![b'a'; 20_000], b"\nend".to_vec()].concat();
    assert_eq!(file.fwrite(&line), Some(20_004));
    assert!(file.rewind());
    assert_eq!(file.fgets().map(|read| read.len()), Some(20_001));
    assert_eq!(file.fgets(), Some(b"end".to_vec()));
    assert!(file.feof());
}

#[test]
fn fopen_answers_none_for_a_file_that_is_not_there() {
    let mut said = Vec::new();
    assert!(fopen(b"/no/such/file", b"r", &mut |message| said.push(message.to_owned())).is_none());
    assert!(fopen(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml").as_bytes(), b"r", &mut |_| {}).is_some());
    assert_eq!(said, ["fopen(/no/such/file): Failed to open stream: No such file or directory"]);
}

#[test]
fn proc_open_pipes_a_programs_input_and_output() {
    let Some(mut errors) = tmpfile() else {
        panic!("a temporary file opens");
    };
    let command: [&[u8]; 3] = [b"sh", b"-c", b"cat; echo wrong >&2; exit 3"];
    let Some(mut opened) = proc_open(&command, &errors, true, &mut |_| {}) else {
        panic!("sh starts");
    };
    assert_eq!(opened.input.fwrite(b"line\nrest"), Some(9));
    drop(opened.input);
    assert_eq!(opened.output.fgets(), Some(b"line\n".to_vec()));
    assert_eq!(opened.output.stream_get_contents(), b"rest");
    assert_eq!(opened.child.proc_close(), 3);
    assert!(errors.rewind());
    assert_eq!(errors.stream_get_contents(), b"wrong\n");
}

#[test]
fn proc_terminate_ends_a_program_with_a_signal() {
    let Some(errors) = tmpfile() else {
        panic!("a temporary file opens");
    };
    let command: [&[u8]; 2] = [b"sleep", b"30"];
    let Some(mut opened) = proc_open(&command, &errors, false, &mut |_| {}) else {
        panic!("sleep starts");
    };
    assert!(opened.output.stream_set_blocking(false));
    assert_eq!((opened.output.fread(16), opened.output.feof()), (Vec::new(), false));
    assert!(opened.child.proc_get_status().running);
    assert!(opened.child.proc_terminate(9));
    assert_eq!(opened.child.proc_close(), -1);
}

#[test]
fn proc_open_warns_of_a_program_that_cannot_start() {
    let Some(errors) = tmpfile() else {
        panic!("a temporary file opens");
    };
    let mut warnings = 0;
    assert!(proc_open(&[b"/no/such/program"], &errors, false, &mut |_| warnings += 1).is_none());
    assert_eq!(warnings, 1);
}
