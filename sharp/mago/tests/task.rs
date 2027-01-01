//! Runs `sharp task` on a project whose `sharp.toml` holds tasks.

use std::path::Path;
use std::process::Command;
use std::process::Output;

use mago_database::process;

const PROJECT: &str = "[workspace]\nname = \"demo/tasks\"\nnamespace = \"Demo\"\n";

const TASKS: &str = r#"
[tasks]
migrate = "echo migrated"
seed = { cmd = "echo seeded", depends-on = ["migrate"], description = "Fill the database" }
deploy = { cmd = "echo to {{ target }}", args = [{ arg = "target", default = "staging", choices = ["staging", "production"] }] }
greet = { cmd = "echo hello {{ name }}", args = ["name"] }
check = ["seed", { task = "deploy", args = ["production"] }]
broken = "exit 7"
after = { cmd = "echo never", depends-on = ["broken"] }
assets = { cmd = "echo built && cp src.txt out.txt", cwd = "web", inputs = ["web/src.txt"], outputs = ["web/out.txt"] }
lint = { cmd = "echo $CI in $(pwd)", cwd = "web", env = { CI = "1" } }
program = "tool"
_token = "echo token"
"#;

fn project(tasks: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("sharp.toml"), format!("{PROJECT}{tasks}")).unwrap();
    std::fs::create_dir_all(directory.path().join("app")).unwrap();
    std::fs::create_dir_all(directory.path().join("web")).unwrap();
    std::fs::write(directory.path().join("web/src.txt"), "one").unwrap();
    directory
}

fn sharp(workspace: &Path, arguments: &[&str]) -> Output {
    process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never"])
            .args(arguments)
            .env("MAGO_LOG", "warn")
            .env_remove("CI")
            .current_dir(workspace),
    )
    .unwrap()
}

fn ran(workspace: &Path, words: &[&str]) -> (Option<i32>, String, String) {
    let output = sharp(workspace, &[&["task"], words].concat());

    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn a_task_runs_after_the_tasks_it_depends_on_each_once() {
    let directory = project(TASKS);

    let (code, stdout, stderr) = ran(directory.path(), &["seed"]);
    assert_eq!((code, stdout.as_str()), (Some(0), "migrated\nseeded\n"), "{stderr}");
    assert!(stderr.contains("migrate: echo migrated\n") && stderr.contains("seed: echo seeded\n"), "{stderr}");

    let (_, stdout, stderr) = ran(directory.path(), &["check"]);
    assert_eq!(stdout, "migrated\nseeded\nto production\n", "{stderr}");

    let (code, stdout, stderr) = ran(directory.path(), &["after"]);
    assert_eq!((code, stdout.as_str()), (Some(7), ""), "{stderr}");
}

#[test]
fn a_task_takes_arguments_and_passes_the_rest_to_its_command() {
    let directory = project(TASKS);
    let cases: [(&[&str], &str); 5] = [
        (&["deploy"], "to staging\n"),
        (&["deploy", "production"], "to production\n"),
        (&["deploy", "--", "--force", "a  b", "it's"], "to staging --force a  b it's\n"),
        (&["deploy", "production", "--now"], "to production --now\n"),
        (&["migrate", "--", "--step", "$HOME"], "migrated --step $HOME\n"),
    ];

    for (words, expected) in cases {
        let (code, stdout, stderr) = ran(directory.path(), words);
        assert_eq!((code, stdout.as_str()), (Some(0), expected), "{words:?}: {stderr}");
    }
}

#[test]
fn a_task_that_cannot_run_is_refused() {
    let directory = project(TASKS);
    let names = "_token, after, assets, broken, check, deploy, greet, lint, migrate, program, seed";
    let cases: [(&[&str], String); 3] = [
        (&["sead"], format!("error: sharp.toml has no task `sead`. It has: {names}.\n")),
        (&["deploy", "prod"], "error: `deploy` takes staging or production for `target`, not `prod`.\n".to_owned()),
        (&["greet"], "error: `greet` needs its argument `name`.\n".to_owned()),
    ];

    for (words, expected) in cases {
        let (code, _, stderr) = ran(directory.path(), words);
        assert_eq!((code, stderr), (Some(1), expected), "{words:?}");
    }
}

#[test]
fn a_wrong_task_in_sharp_toml_stops_every_command() {
    let cases = [
        (
            "[tasks]\nseed = { cmd = \"true\", depends-on = [\"migrat\"] }\n",
            "sharp.toml's task `seed` depends on `migrat`, which is no task. It has: seed.",
        ),
        (
            "[tasks]\nbuild = [\"check\"]\ncheck = [\"build\"]\n",
            "sharp.toml's tasks depend on each other: build, check, build.",
        ),
        (
            "[tasks]\nseed = { cmd = \"true\", depends = [] }\n",
            "sharp.toml's task `seed` has no key `depends`. It takes: args, clean-env, cmd, cores, cwd, depends-on, \
             description, env, inputs, limit, outputs.",
        ),
    ];

    for (tasks, expected) in cases {
        let directory = project(tasks);
        for command in ["task", "build"] {
            let output = sharp(directory.path(), &[command]);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(2), "{command}: {stderr}");
            assert!(stderr.contains(expected), "{command}: {stderr}");
        }
    }
}

#[test]
fn a_task_with_inputs_and_outputs_is_skipped_until_one_changes() {
    let directory = project(TASKS);
    let root = directory.path();
    let runs = || {
        let (code, stdout, stderr) = ran(root, &["assets"]);
        assert_eq!(code, Some(0), "{stderr}");
        match stdout.as_str() {
            "built\n" => true,
            "" if stderr == "assets: up to date\n" => false,
            _ => panic!("{stdout}{stderr}"),
        }
    };

    assert!(runs());
    assert!(!runs());
    let built = sharp(root, &["build"]);
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    assert!(!runs(), "a build deleted the record");
    std::fs::write(root.join("web/src.txt"), "two").unwrap();
    assert!(runs());
    std::fs::remove_file(root.join("web/out.txt")).unwrap();
    assert!(runs());
}

#[test]
fn a_task_has_its_folder_its_variables_and_the_packages_programs() {
    let directory = project(TASKS);
    let root = directory.path();
    std::fs::create_dir_all(root.join("vendor/bin")).unwrap();
    crate::common::script(&root.join("vendor/bin/tool"), "echo from the package\n");

    let (_, stdout, stderr) = ran(root, &["lint"]);
    assert!(stdout.starts_with("1 in ") && stdout.ends_with("/web\n"), "{stdout}{stderr}");

    let (_, stdout, stderr) = ran(root, &["program"]);
    assert_eq!(stdout, "from the package\n", "{stderr}");
}

#[test]
fn the_tasks_are_listed_without_the_hidden_ones() {
    let directory = project(TASKS);
    let (code, stdout, stderr) = ran(directory.path(), &[]);
    let listed = "after\nassets\nbroken\ncheck\ndeploy    [target]\ngreet     [name]\nlint\nmigrate\nprogram\n\
                  seed      Fill the database\n";
    assert_eq!((code, stdout.as_str()), (Some(0), listed), "{stderr}");

    let (code, stdout, stderr) = ran(project("").path(), &[]);
    assert_eq!((code, stdout.as_str()), (Some(0), "sharp.toml has no tasks.\n"), "{stderr}");
}

/// The `all cores`, `slowest core`, `waits` and `time` of the table's line that starts with `name`, in milliseconds.
fn line(table: &str, name: &str) -> [u64; 4] {
    let (_, rows) = table.split_once("all cores").unwrap_or_else(|| panic!("{table}"));
    let line = rows.lines().find(|line| line.trim_start().starts_with(name)).unwrap_or_else(|| panic!("{table}"));
    let columns: Vec<u64> = line
        .split_ascii_whitespace()
        .filter_map(|word| match word.strip_suffix("ms") {
            Some(milliseconds) => milliseconds.parse::<f64>().ok().map(|milliseconds| milliseconds.round() as u64),
            None => word.strip_suffix('s')?.parse::<f64>().ok().map(|seconds| (seconds * 1000.0).round() as u64),
        })
        .collect();

    columns.get(..4).and_then(|columns| columns.try_into().ok()).unwrap_or_else(|| panic!("{table}"))
}

#[test]
fn a_task_says_what_each_step_worked_and_waited() {
    let directory = project(
        "[tasks]\n\
         rest = \"sleep 1\"\n\
         burn = { cmd = \"sh -c 'i=0; while [ $i -lt 400000 ]; do i=$((i+1)); done'\", depends-on = [\"rest\"] }\n",
    );

    let (code, _, stderr) = ran(directory.path(), &["burn"]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stderr.contains("all cores   slowest core   waits    time\nburn, on 1 core"), "{stderr}");
    let [all, rest, burn] = ["burn, on 1 core", "rest", "burn "].map(|name| line(&stderr, name));
    // A busy computer charges some of sharp's own work to the step, so the second of the sleep is its time, most of it
    // waited.
    assert!(rest[3] >= 900 && rest[0] < rest[2], "{stderr}");
    assert!(burn[0] >= 100 && burn[2] < burn[0] / 4, "{stderr}");
    for column in 0..4 {
        assert_eq!(all[column], rest[column] + burn[column], "{stderr}");
    }
}

#[cfg(unix)]
#[test]
fn a_task_past_its_limit_is_ended_with_every_program_it_started() {
    let directory = project(
        "[tasks]\n\
         slow = { cmd = \"sh -c 'sleep 600 & echo $! > started; wait'; echo went-on\", limit = \"500ms\" }\n\
         after = { cmd = \"echo never\", depends-on = [\"slow\"] }\n",
    );

    let (code, stdout, stderr) = ran(directory.path(), &["after"]);
    assert_eq!((code, stdout.as_str()), (Some(1), ""), "{stderr}");
    assert!(stderr.contains("error: slow was ended at its limit of 500ms.\n"), "{stderr}");
    assert!(stderr.contains("of 500ms, ended\n"), "{stderr}");
    let started = std::fs::read_to_string(directory.path().join("started")).unwrap();
    let alive = process::output(Command::new("ps").args(["-o", "stat=", "-p", started.trim()])).unwrap();
    let state = String::from_utf8_lossy(&alive.stdout);
    assert!(state.trim().is_empty() || state.starts_with('Z'), "the program still runs: {state}");
}

#[test]
fn a_task_takes_its_cores_and_its_limit_only_as_a_number_and_a_time() {
    for (key, message) in [
        ("cores = 0", "a whole number above 0 as its `cores`"),
        ("limit = 30", "a time such as \"500ms\", \"30s\" or \"5m\" as its `limit`"),
        ("limit = \"soon\"", "a time such as \"500ms\", \"30s\" or \"5m\" as its `limit`"),
    ] {
        let directory = project(&format!("[tasks]\nseed = {{ cmd = \"true\", {key} }}\n"));

        let (code, _, stderr) = ran(directory.path(), &["seed"]);
        assert_eq!(code, Some(2), "{stderr}");
        assert!(stderr.contains(message), "{stderr}");
    }
}
