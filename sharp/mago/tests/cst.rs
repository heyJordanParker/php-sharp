use std::path::Path;
use std::process::Command;
use std::process::Output;

use mago_database::process;

fn run(file: &str, arguments: &[&str]) -> Output {
    let workspace = tempfile::tempdir().unwrap();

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

#[test]
fn the_tokens_of_a_php_sharp_file_are_each_word_with_what_it_is() {
    let output = run("words.sharp", &["--tokens"]);

    assert_eq!(output.status.code(), Some(0), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).lines().collect::<Vec<_>>().join("\n"),
        "keyword namespace\ntype App\n\
         keyword public\nkeyword class\ntype Timer\n\
         comment // Counts the rounds.\n\
         keyword public\ntype int\nproperty get\nkeyword get\nkeyword init\noperator =\nnumber 3\n\
         keyword public\ntype int\nproperty init\nkeyword get\nkeyword set\noperator =\nnumber 0\n\
         keyword public\ntype string\nmethod when\ntype int\nvariable when\noperator =>\n\
         keyword match\nvariable when\n\
         type int\nvariable n\nkeyword when\nvariable n\noperator >\nkeyword this\noperator .\nproperty get\n\
         operator =>\nstring `\nstring late \nvariable n\nstring `\n\
         type int\noperator =>\nstring \"early\""
    );
}

#[test]
fn the_tokens_of_a_php_sharp_file_as_json_give_each_words_type_text_and_place() {
    let output = run("words.sharp", &["--tokens", "--json"]);
    let words: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();

    assert_eq!(words[0], serde_json::json!({"type": "keyword", "text": "namespace", "start": 0, "end": 9}));
}
