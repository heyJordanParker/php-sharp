//! sharp-perf's integration tests, which run through its library as the command does.

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use sharp_perf::collector::compiler::add_laws;
use sharp_perf::collector::compiler::edited_code;
use sharp_perf::collector::compiler::laws_of;
use sharp_perf::collector::parse;
use sharp_perf::compare::rises;
use sharp_perf::diff::lines;
use sharp_perf::history::Past;
use sharp_perf::history::add;
use sharp_perf::history::functions;
use sharp_perf::history::last;
use sharp_perf::result::Counted;
use sharp_perf::result::Metric;
use sharp_perf::result::Suite;
use sharp_perf::result::write;

fn counted(commit: &str, value: f64) -> Counted {
    let metrics = BTreeMap::from([(
        "instructions_per_request".to_owned(),
        Metric { value, spread: 0.1, bar: Some(1.015), zero_ok: false, floor: 0.0 },
    )]);
    let functions = BTreeMap::from([("value::Array::push".to_owned(), 40)]);
    Counted { suite: Suite::Request, commit: commit.to_owned(), platform: "test".to_owned(), metrics, functions }
}

fn written(folder: &Path, counted: &Counted) -> PathBuf {
    let path = folder.join(format!("{}.json", counted.commit));
    write(&path, counted).unwrap();
    path
}

fn past(values: &[f64]) -> Vec<Past> {
    values.iter().map(|value| Past { commit: "p".to_owned(), metrics: counted("p", *value).metrics }).collect()
}

#[test]
fn callgrinds_output_counts_each_functions_own_instructions_in_every_process() {
    let output =
        "events: Ir\nfn=(1) main\n10 100\ncfn=(2) helper\ncalls=3 20\n10 900\n11 50\nfn=(2)\n20 900\nfn=(1)\n+1 5\n";

    let profile = parse(output);

    assert_eq!(profile.functions["main"], 155);
    assert_eq!(profile.functions["helper"], 900);
    assert_eq!(profile.total(), 1055);
}

#[test]
fn cachegrinds_output_is_read_by_the_same_parser() {
    let output = "events: Ir\nfn=work\n1 70\n2 30\nfn=idle\n3 5\nsummary: 105\n";

    assert_eq!(parse(output).total(), 105);
}

#[test]
fn a_result_that_counted_nothing_is_refused_and_nothing_is_written() {
    let folder = tempfile::tempdir().unwrap();
    let database = folder.path().join("sharp-perf.sqlite");
    let good = written(folder.path(), &counted("a", 40.0));
    let broken = written(folder.path(), &counted("b", 0.0));

    let error = add(&database, &[good, broken]).unwrap_err().to_string();

    assert!(error.contains("measured nothing"), "{error}");
    assert!(last(&database, Suite::Request, "z", 10).unwrap().is_empty());
}

#[test]
fn the_history_gives_the_newest_commits_first_and_replaces_a_commit_counted_twice() {
    let folder = tempfile::tempdir().unwrap();
    let database = folder.path().join("sharp-perf.sqlite");
    for (commit, value) in [("a", 10.0), ("b", 20.0), ("a", 30.0)] {
        add(&database, &[written(folder.path(), &counted(commit, value))]).unwrap();
    }

    let history = last(&database, Suite::Request, "z", 10).unwrap();

    let seen: Vec<_> =
        history.iter().map(|run| (run.commit.as_str(), run.metrics["instructions_per_request"].value)).collect();
    assert_eq!(seen, [("a", 30.0), ("b", 20.0)]);
    assert_eq!(functions(&database, Suite::Request, "a").unwrap().unwrap()["value::Array::push"], 40);
}

#[test]
fn a_count_within_its_bar_of_the_median_is_no_rise() {
    let mut out = Vec::new();

    let found = rises(&counted("n", 39_900.0), &past(&[39_500.0, 39_484.0, 39_531.0]), false, &mut out).unwrap();

    assert!(found.is_empty());
    assert!(String::from_utf8(out).unwrap().contains("within noise"));
}

#[test]
fn a_count_past_its_bar_is_a_rise_that_one_outlier_in_the_history_does_not_hide() {
    let mut out = Vec::new();

    let found = rises(&counted("n", 41_000.0), &past(&[39_500.0, 39_484.0, 50_000.0]), false, &mut out).unwrap();

    assert_eq!(found.len(), 1);
    assert_eq!(found[0].row, "request.instructions_per_request");
}

#[test]
fn a_function_that_grew_is_named_with_its_gain_first() {
    let before = BTreeMap::from([("value::Array::push".to_owned(), 1000), ("server::read_headers".to_owned(), 500)]);
    let after = BTreeMap::from([
        ("value::Array::push".to_owned(), 2812),
        ("server::read_headers".to_owned(), 903),
        ("value::Array::pop".to_owned(), 7),
    ]);

    assert_eq!(
        lines(&before, &after),
        ["+1,812  value::Array::push", "+403  server::read_headers", "+7  value::Array::pop"]
    );
}

fn with_laws(commit: &str, heartbeats: &[(&str, u64, bool)]) -> Counted {
    let mut counted = Counted {
        suite: Suite::Compiler,
        commit: commit.to_owned(),
        platform: "test".to_owned(),
        metrics: BTreeMap::new(),
        functions: BTreeMap::new(),
    };
    let laws = heartbeats
        .iter()
        .map(|(name, heartbeats, proved)| {
            ((*name).to_owned(), sharp_perf::collector::compiler::Law { proved: *proved, heartbeats: *heartbeats })
        })
        .collect();
    add_laws(&mut counted, &laws, heartbeats.iter().map(|law| law.1).sum());
    counted
}

fn past_of(counted: &Counted, times: usize) -> Vec<Past> {
    (0..times).map(|_| Past { commit: "p".to_owned(), metrics: counted.metrics.clone() }).collect()
}

#[test]
fn a_law_is_a_rise_past_its_bar_and_six_thousand_heartbeats_above_the_last_commits() {
    let before = with_laws("p", &[("Small", 2, true), ("Large", 400, true)]);
    let mut out = Vec::new();

    let found =
        rises(&with_laws("n", &[("Small", 7, true), ("Large", 444, true)]), &past_of(&before, 3), false, &mut out)
            .unwrap();
    assert!(found.iter().all(|rise| rise.row != "compiler.law.Small"), "5 above is noise");
    assert!(found.iter().any(|rise| rise.row == "compiler.law.Large"), "44 above is 1.11 times and past 6");
}

#[test]
fn a_law_no_longer_proved_or_no_longer_judged_is_a_rise() {
    let before = with_laws("p", &[("A", 100, true), ("B", 100, true)]);
    let mut out = Vec::new();

    let found = rises(&with_laws("n", &[("A", 100, false)]), &past_of(&before, 3), true, &mut out).unwrap();
    let rows: Vec<&str> = found.iter().map(|rise| rise.row.as_str()).collect();

    assert!(rows.contains(&"compiler.unproved_laws"), "{rows:?}");
    assert!(rows.contains(&"compiler.law.B"), "{rows:?}");
}

#[test]
fn the_compile_logs_name_each_law_with_its_heartbeats() {
    let log = "The law Offers.Total ended proved after 0.4 s and 12 thousand heartbeats of the provers' time.\n\
        The law Seats.Free ended timed out after 9.0 s and 300 thousand heartbeats of the provers' time.\n";

    let laws = laws_of(log);

    assert_eq!(laws["Offers.Total"].heartbeats, 12);
    assert!(laws["Offers.Total"].proved);
    assert!(!laws["Seats.Free"].proved);
}

#[test]
fn the_edit_adds_a_statement_to_a_method_and_a_parameter_to_the_constructor() {
    let code = "class Score\n{\n    public Score(int a)\n    {\n    }\n\n    public int doubled()\n    {\n        return 1;\n    }\n}\n";

    let method = edited_code(code, "method", 2).unwrap();
    let constructor = edited_code(code, "constructor", 3).unwrap();

    assert!(method.contains("doubled()\n    {\n        const speedProbe2 = 2;"), "{method}");
    assert!(constructor.contains("(int a, int speedProbe3 = 3)"), "{constructor}");
}

/// A project, a sharp that logs one law, and a composer that does nothing, in a folder of their own.
fn stub_project(folder: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let project = folder.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("composer.json"), "{}").unwrap();
    std::fs::write(project.join("composer.lock"), "{}").unwrap();
    std::fs::write(project.join("a"), "").unwrap();
    std::fs::create_dir_all(folder.join("bin")).unwrap();
    std::fs::write(folder.join("bin/composer"), "#!/bin/sh\n").unwrap();
    std::fs::write(
        folder.join("sharp"),
        "#!/bin/sh\ncase \"$*\" in\n*--version) echo \"sharp 1.2.3\" ;;\n*build) echo \"The law App.Money.sum ended proved \
         after 0.1 s and 10 thousand heartbeats of the provers' time.\" >&2 ;;\nesac\n",
    )
    .unwrap();
    for script in ["bin/composer", "sharp"] {
        std::fs::set_permissions(folder.join(script), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    project
}

fn collect_project(folder: &Path, project: &Path, more: &[&str]) -> std::process::Output {
    let path = format!("{}:{}", folder.join("bin").display(), std::env::var("PATH").unwrap());
    std::process::Command::new(env!("CARGO_BIN_EXE_sharp-perf"))
        .env("PATH", path)
        .args(["collect", "--commit", "abc", "--out"])
        .arg(folder.join("result.json"))
        .arg("compiler")
        .arg("--sharp")
        .arg(folder.join("sharp"))
        .arg("--project")
        .arg(project)
        .args(more)
        .output()
        .unwrap()
}

#[test]
fn a_project_run_without_the_file_to_edit_stops_before_measuring() {
    let folder = tempfile::tempdir().unwrap();
    let project = stub_project(folder.path());

    let output = collect_project(folder.path(), &project, &[]);

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--edit"), "{output:?}");
}

#[test]
fn a_project_is_prepared_once_and_counted_in_a_copy_beside_it() {
    let folder = tempfile::tempdir().unwrap();
    let project = stub_project(folder.path());

    let first = collect_project(folder.path(), &project, &["--edit", "a", "--scenarios", "feedback"]);
    let second = collect_project(folder.path(), &project, &["--edit", "a", "--scenarios", "feedback"]);

    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    assert!(second.status.success(), "{}", String::from_utf8_lossy(&second.stderr));
    let printed = String::from_utf8_lossy(&second.stderr);
    assert!(printed.contains("reused"), "{printed}");
    let counted = sharp_perf::result::read(&folder.path().join("result.json")).unwrap();
    assert!(counted.metrics.contains_key("feedback_wall_s"));
    assert_eq!(counted.metrics["law.App.Money.sum"].value, 10.0);
    let copies: Vec<_> = std::fs::read_dir(folder.path())
        .unwrap()
        .filter_map(|entry| entry.ok().map(|entry| entry.file_name().to_string_lossy().into_owned()))
        .filter(|name| name.starts_with("project-prepared-") && name.len() == "project-prepared-".len() + 12)
        .collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
}
