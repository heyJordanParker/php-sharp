use sharp_runtime::ValueError;
use sharp_runtime::file::chdir;
use sharp_runtime::file::is_dir;
use sharp_runtime::file::pathinfo_extension;
use sharp_runtime::file::pathinfo_filename;
use sharp_runtime::process;
use sharp_runtime::runs::sharp_run_answer;
use sharp_runtime::runs::sharp_run_start;
use sharp_runtime::value::Text;

#[test]
fn pathinfo_answers_the_last_parts_name_and_extension() {
    let cases = [
        ("a.txt", "txt", "a"),
        ("/x/y.tar.gz", "gz", "y.tar"),
        ("noext", "", "noext"),
        (".hidden", "hidden", ""),
        ("dir/", "", "dir"),
        ("", "", ""),
        ("/", "", ""),
        ("a.", "", "a"),
        ("x.y/z", "", "z"),
    ];
    for (path, extension, name) in cases {
        assert_eq!(pathinfo_extension(path.as_bytes()), extension.as_bytes(), "{path}");
        assert_eq!(pathinfo_filename(path.as_bytes()), name.as_bytes(), "{path}");
    }
}

#[test]
fn is_dir_and_chdir_read_the_disk() {
    let folder = env!("CARGO_MANIFEST_DIR");

    assert!(is_dir(folder.as_bytes()) && is_dir(format!("file://{folder}").as_bytes()));
    assert!(
        !is_dir(b"/no/such/folder")
            && !is_dir(b"")
            && !is_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml").as_bytes())
    );
    assert!(!chdir(b"/no/such/folder"));
}

#[test]
fn putenv_sets_and_removes_what_getenv_reads() {
    let name = b"SHARP_RUNTIME_TEST";
    assert_eq!(process::getenv(name), None);
    assert_eq!(process::putenv(b"SHARP_RUNTIME_TEST=1"), Ok(true));
    assert_eq!(process::getenv(name), Some(b"1".to_vec()));
    assert_eq!(process::putenv(b"SHARP_RUNTIME_TEST="), Ok(true));
    assert_eq!(process::getenv(name), Some(Vec::new()));
    assert_eq!(process::putenv(name), Ok(true));
    assert_eq!(process::getenv(name), None);
    let refused = ValueError("putenv(): Argument #1 ($assignment) must have a valid syntax");
    assert_eq!(process::putenv(b"=x"), Err(refused));
}

#[test]
fn the_process_answers_for_itself() {
    assert!(process::getmypid() > 0);
    assert!(process::gethostname().is_some_and(|name| !name.is_empty()));
    assert!(!process::posix_isatty(-1) && !process::posix_isatty(1 << 40));
    assert!(process::posix_kill(process::getmypid(), 0));
    assert!(!process::posix_kill(1 << 40, 0));
    assert_eq!(process::usleep(1), Ok(()));
    assert_eq!(
        process::usleep(-1),
        Err(ValueError("usleep(): Argument #1 ($microseconds) must be between 0 and 4294967295"))
    );
}

/// PHP 8.5 answers so for this command.
#[test]
fn escapeshellcmd_escapes_what_a_shell_reads() {
    let escaped = sharp_runtime::process::escapeshellcmd(b"a \"b\" c'd ; $ \n");

    assert_eq!(escaped, b"a \"b\" c\\'d \\; \\$ \\\n");
}

#[test]
fn a_run_hands_the_program_the_file_its_steps_go_in() {
    let code = "printf %s \"$SHARP_STEPS\"";
    let request = format!("process\n\n/steps/file\n2:sh2:-c{}:{code}", code.len());

    let answer = sharp_run_answer(sharp_run_start(Text::new(request.into_bytes())));

    assert_eq!(&*answer, b"+0\n11:/steps/file0:");
}
