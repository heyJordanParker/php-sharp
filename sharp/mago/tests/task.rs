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
            "sharp.toml's task `seed` has no key `depends`. It takes: args, clean-env, cmd, cwd, depends-on, \
             description, env, inputs, outputs.",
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
    use std::os::unix::fs::PermissionsExt;

    let directory = project(TASKS);
    let root = directory.path();
    let tool = root.join("vendor/bin/tool");
    std::fs::create_dir_all(root.join("vendor/bin")).unwrap();
    std::fs::write(&tool, "#!/bin/sh\necho from the package\n").unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();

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
