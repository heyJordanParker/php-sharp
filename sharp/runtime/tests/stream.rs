use sharp_runtime::child::Descriptor;
use sharp_runtime::child::Program;
use sharp_runtime::child::Setting;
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
fn fread_reads_the_length_asked_of_a_file_longer_than_a_chunk() {
    let Some(mut file) = tmpfile() else {
        panic!("a temporary file opens");
    };
    assert_eq!(file.fwrite(&vec![b'a'; 30_000]), Some(30_000));
    assert!(file.rewind());
    assert_eq!(file.fread(20_000).len(), 20_000);
    assert_eq!(file.fread(20_000).len(), 10_000);
    assert!(file.feof());
}

#[test]
fn fopen_answers_none_for_a_file_that_is_not_there() {
    let mut said = Vec::new();
    assert!(fopen(b"/no/such/file", b"r", &mut |message| said.push(message.to_owned())).is_none());
    assert!(fopen(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml").as_bytes(), b"r", &mut |_| {}).is_some());
    assert_eq!(said, ["fopen(/no/such/file): Failed to open stream: No such file or directory"]);
}

fn listed(words: &[&str]) -> Program {
    Program::Listed(words.iter().map(|word| word.as_bytes().to_vec()).collect())
}

fn pipes() -> Vec<(i64, Descriptor)> {
    vec![(0, Descriptor::Pipe { read: true }), (1, Descriptor::Pipe { read: false })]
}

#[test]
fn proc_open_pipes_a_programs_input_and_output() {
    let program = Program::Line(b"cat; echo wrong >&2; exit 3".to_vec());
    let mut descriptors = pipes();
    descriptors.push((2, Descriptor::Redirect(1)));
    let Some(mut opened) = proc_open(&program, descriptors, &Setting::default(), &mut |_| {}) else {
        panic!("sh starts");
    };
    let (Some((_, mut output)), Some((_, mut input))) = (opened.pipes.pop(), opened.pipes.pop()) else {
        panic!("both pipes open");
    };
    assert_eq!(input.fwrite(b"line\nrest"), Some(9));
    drop(input);
    assert_eq!(output.fgets(), Some(b"line\n".to_vec()));
    assert_eq!(output.stream_get_contents(), b"restwrong\n");
    assert_eq!(opened.process.proc_close(), 3);
}

#[test]
fn proc_open_starts_a_program_in_a_folder_with_an_environment() {
    let setting =
        Setting { folder: Some(b"/".to_vec()), environment: Some(vec![b"HELD=yes".to_vec()]), ..Setting::default() };
    let program = Program::Line(b"pwd; echo $HELD >&3".to_vec());
    let descriptors = vec![(1, Descriptor::Pipe { read: false }), (3, Descriptor::Pipe { read: false })];
    let Some(mut opened) = proc_open(&program, descriptors, &setting, &mut |_| {}) else {
        panic!("sh starts");
    };
    let read: Vec<Vec<u8>> = opened.pipes.iter_mut().map(|(_, pipe)| pipe.stream_get_contents()).collect();
    assert_eq!(read, [b"/\n".to_vec(), b"yes\n".to_vec()]);
    assert_eq!(opened.process.proc_close(), 0);
}

#[test]
fn proc_terminate_ends_a_program_with_a_signal() {
    let Some(mut opened) = proc_open(&listed(&["sleep", "30"]), pipes(), &Setting::default(), &mut |_| {}) else {
        panic!("sleep starts");
    };
    let Some((_, mut output)) = opened.pipes.pop() else {
        panic!("the output pipe opens");
    };
    assert!(output.stream_set_blocking(false));
    assert_eq!((output.fread(16), output.feof()), (Vec::new(), false));
    assert!(opened.process.proc_get_status().running);
    assert!(opened.process.proc_terminate(9));
    assert_eq!(opened.process.proc_close(), 9);
}

#[test]
fn proc_open_warns_of_a_program_that_cannot_start() {
    let mut warnings = 0;
    let missing = listed(&["/no/such/program"]);
    assert!(proc_open(&missing, Vec::new(), &Setting::default(), &mut |_| warnings += 1).is_none());
    assert_eq!(warnings, 1);
}

#[test]
fn stream_get_meta_data_tells_how_a_stream_was_opened() {
    use sharp_runtime::mixed::Mixed;
    use sharp_runtime::value::Key;
    use sharp_runtime::value::Text;

    let Some(held) = sharp_runtime::stream::fopen(b"php://memory", b"w+", &mut |_| {}) else {
        panic!("memory opens");
    };
    let told = held.stream_get_meta_data();
    let at = |name: &str| told.get(&Key::Text(Text::new(name.as_bytes().to_vec())));
    assert_eq!(told.len(), 9);
    assert!(matches!(at("mode"), Some(Mixed::String(mode)) if mode.to_vec() == b"w+b"));
    assert!(matches!(at("seekable"), Some(Mixed::Bool(true))));
}

#[test]
fn select_leaves_the_descriptors_that_are_ready() {
    use std::os::fd::AsRawFd;

    let Ok((reader, mut writer)) = std::io::pipe() else {
        panic!("a pipe opens");
    };
    let watched = [vec![reader.as_raw_fd()], Vec::new(), Vec::new()];
    let mut sets = watched.clone();
    assert_eq!(sharp_runtime::stream::select(&mut sets, Some((0, 0))).ok(), Some(0));
    assert!(sets[0].is_empty());
    assert_eq!(std::io::Write::write(&mut writer, b"x").ok(), Some(1));
    let mut sets = watched.clone();
    assert_eq!(sharp_runtime::stream::select(&mut sets, None).ok(), Some(1));
    assert_eq!(sets, watched);
}
