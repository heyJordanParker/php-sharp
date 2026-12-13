use std::path::Path;
use std::process::Command;
use std::process::Output;

use mago_database::process;

fn run(file: &str, arguments: &[&str]) -> Output {
    let workspace = tempfile::tempdir().unwrap();
    std::fs::write(workspace.path().join("mago.toml"), "").unwrap();

    process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "debug", "cst"])
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cst").join(file))
            .args(["--reporting-target", "stderr", "--reporting-format", "short"])
            .args(arguments)
            .env("MAGO_LOG", "off")
            .current_dir(workspace.path()),
    )
    .unwrap()
}

#[test]
fn parse_errors_fail_without_hiding_output() {
    for (arguments, expected) in [(&[][..], "Program"), (&["--json"], "\"program\""), (&["--names"], "Resolved Names")]
    {
        let output = run("invalid.php", arguments);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains("invalid.php"), "{stderr}");
        assert!(String::from_utf8_lossy(&output.stdout).contains(expected));
    }
}
