//! Runs `sharp publish` on a project that mixes PHP# and PHP files, with a PHP# package in `vendor/`.

mod common;

use std::path::Path;
use std::process::Command;
use std::process::Output;

use mago_database::process;

use common::compiling::MONEY;
use common::compiling::ORDER;
use common::compiling::compile_lines;
use common::compiling::compile_succeeds;
use common::compiling::files_under;
use common::compiling::generation_files;
use common::compiling::issue_lines;
use common::compiling::newest_generation;
use common::compiling::printed;
use common::compiling::project;
use common::compiling::write;

/// `sharp publish` in `root`, with each issue on one line as `compile_lines` prints it.
fn publish(root: &Path) -> Output {
    process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "publish"])
            .env("MAGO_LOG", "info")
            .env("MAGO_REPORTING_FORMAT", "emacs")
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap()
}

#[test]
fn a_published_project_holds_only_what_the_runtime_reads() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);
    write(root, "app/Order.sharp", &ORDER.replace("extra + 1", "extra + 2"));
    compile_succeeds(root);
    assert!(root.join(".sharp/analysis-objects").is_dir());
    assert!(root.join(".sharp/inputs.json").is_file());
    let read_before = generation_files(&newest_generation(root));

    let output = publish(root);

    assert!(output.status.success(), "{}", printed(&output));
    let newest = newest_generation(root);
    let listed: Vec<String> =
        files_under(&root.join(".sharp")).into_iter().map(|path| path.display().to_string()).collect();
    let packs: Vec<&String> = listed.iter().filter(|path| path.starts_with("objects/pack/pack-")).collect();
    let [index, pack] = packs[..] else {
        panic!("{listed:?}");
    };
    assert!(index.ends_with(".idx") && pack.ends_with(".pack"), "{listed:?}");
    let generation = format!("generations/{}", newest.file_name().unwrap().to_str().unwrap());
    let mut expected = vec!["autoload.php", "classes.php", "exports.php", &generation, index, pack];
    expected.sort();
    assert_eq!(listed, expected);
    assert_eq!(generation_files(&newest), read_before);
}

#[test]
fn a_publish_with_a_refused_file_exits_1_and_deletes_nothing() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);
    write(root, "app/Order.sharp", &ORDER.replace("return extra + 1;", "return \"text\";"));
    let refused = compile_lines(root);
    assert_eq!(refused.status.code(), Some(1), "{}", printed(&refused));
    let before = files_under(&root.join(".sharp"));

    let output = publish(root);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert_eq!(issue_lines(&output), issue_lines(&refused));
    assert_eq!(files_under(&root.join(".sharp")), before);
}
