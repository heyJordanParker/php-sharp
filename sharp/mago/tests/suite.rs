#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::use_debug,
    clippy::panic_in_result_fn,
    clippy::missing_panics_doc,
    clippy::missing_errors_doc
)]

use std::env;
use std::path::Path;
use std::process::Command;

use libtest_mimic::Failed;
use libtest_mimic::Trial;
use mago_database::process;

/// The file in each case's folder that holds what `sharp build` reports there.
const SNAPSHOT: &str = "snapshot.txt";

/// Copies the case at `from` into `to`, so the build's `.sharp` folder lands outside the repository.
fn copy_case(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_case(&entry.path(), &target);
        } else if entry.file_name() != SNAPSHOT {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// What `sharp build` reports for the case at `dir`, one issue to a line, sorted.
fn report(bin: &Path, dir: &Path, name: &str) -> String {
    let copy = tempfile::tempdir().unwrap();
    copy_case(dir, copy.path());
    let output = process::output(
        Command::new(bin)
            .args(["--no-version-check", "--colors", "never", "--threads", "4", "build", "--reporting-format", "emacs"])
            .current_dir(copy.path()),
    )
    .unwrap_or_else(|e| panic!("[{name}] failed to spawn `sharp build`: {e}"));

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut lines: Vec<&str> = stdout.lines().filter(|line| !line.trim().is_empty()).collect();
    lines.sort_unstable();
    lines.iter().map(|line| format!("{line}\n")).collect()
}

fn run(bin: &Path, dir: &Path) -> Result<(), String> {
    let name = dir.file_name().unwrap().to_str().unwrap();

    if !dir.join("composer.json").exists() {
        panic!("[{name}] missing required composer.json");
    }

    let first = report(bin, dir, name);
    if env::var("SHARP_UPDATE_SNAPSHOTS").is_ok() {
        std::fs::write(dir.join(SNAPSHOT), first).unwrap();
        return Ok(());
    }

    let expected = std::fs::read_to_string(dir.join(SNAPSHOT))
        .unwrap_or_else(|e| panic!("[{name}] cannot read {SNAPSHOT}, run with SHARP_UPDATE_SNAPSHOTS=1: {e}"));
    if first != expected {
        return Err(format!("[{name}] `sharp build` reports differ from {SNAPSHOT}:\n{first}"));
    }

    let second = report(bin, dir, name);
    if second != first {
        return Err(format!("[{name}] a second `sharp build` reports differently:\n{second}"));
    }

    Ok(())
}

fn main() {
    let args = libtest_mimic::Arguments::from_args();
    let cases_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("cases");
    let bin = Path::new(env!("CARGO_BIN_EXE_sharp"));

    let mut dirs: Vec<_> = std::fs::read_dir(&cases_dir)
        .unwrap_or_else(|e| panic!("cannot read cases dir {}: {e}", cases_dir.display()))
        .filter_map(|e| {
            let e = e.unwrap();
            e.file_type().unwrap().is_dir().then(|| e.path())
        })
        .collect();
    dirs.sort();

    let trials: Vec<_> = dirs
        .into_iter()
        .map(|dir| {
            let bin = bin.to_owned();
            let name = dir.file_name().unwrap().to_str().unwrap().to_owned();
            Trial::test(name, move || run(&bin, &dir).map_err(Failed::from))
        })
        .collect();

    libtest_mimic::run(&args, trials).exit();
}
