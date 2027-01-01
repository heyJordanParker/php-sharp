//! sharp-perf's integration tests, which run through its library as the command does.

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use sharp_perf::collector::cli::instruction_metric;
use sharp_perf::collector::compiler::Compiler;
use sharp_perf::collector::compiler::add_laws;
use sharp_perf::collector::compiler::collect;
use sharp_perf::collector::compiler::edited_code;
use sharp_perf::collector::compiler::laws_of;
use sharp_perf::collector::parse;
use sharp_perf::compare::rises;
use sharp_perf::compare::rises_since;
use sharp_perf::diff::lines;
use sharp_perf::history::Past;
use sharp_perf::history::add;
use sharp_perf::history::at;
use sharp_perf::history::functions;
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

fn base_of(value: f64) -> Past {
    Past { commit: "p".to_owned(), metrics: counted("p", value).metrics }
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
    assert!(at(&database, Suite::Request, "a").unwrap().is_none());
}

#[test]
fn the_history_gives_the_counts_of_the_commit_asked_for_and_replaces_a_commit_counted_twice() {
    let folder = tempfile::tempdir().unwrap();
    let database = folder.path().join("sharp-perf.sqlite");
    for (commit, value) in [("a", 10.0), ("b", 20.0), ("a", 30.0)] {
        add(&database, &[written(folder.path(), &counted(commit, value))]).unwrap();
    }

    let value = |commit: &str| {
        at(&database, Suite::Request, commit).unwrap().map(|run| run.metrics["instructions_per_request"].value)
    };

    assert_eq!(value("a"), Some(30.0));
    assert_eq!(value("b"), Some(20.0));
    assert_eq!(value("z"), None);
    assert_eq!(functions(&database, Suite::Request, "a").unwrap().unwrap()["value::Array::push"], 40);
}

#[test]
fn a_count_within_its_bar_of_the_base_is_no_rise() {
    let mut out = Vec::new();

    let found = rises(&counted("n", 39_900.0), &base_of(39_500.0), false, &mut out).unwrap();

    assert!(found.is_empty());
    assert!(String::from_utf8(out).unwrap().contains("within noise"));
}

#[test]
fn a_count_past_its_bar_over_the_base_is_a_rise() {
    let mut out = Vec::new();

    let found = rises(&counted("n", 41_000.0), &base_of(39_500.0), false, &mut out).unwrap();

    assert_eq!(found.len(), 1);
    assert_eq!(found[0].row, "request.instructions_per_request");
}

/// A command-line program's count of `value` instructions, as the collector writes it.
fn words(commit: &str, value: f64) -> Counted {
    let metrics = BTreeMap::from([("words_instructions".to_owned(), instruction_metric(value, 0.0))]);
    Counted {
        suite: Suite::Cli,
        commit: commit.to_owned(),
        platform: "test".to_owned(),
        metrics,
        functions: BTreeMap::new(),
    }
}

fn words_base(commit: &str, value: f64) -> Past {
    Past { commit: commit.to_owned(), metrics: words(commit, value).metrics }
}

#[test]
fn a_program_that_retires_9060_more_instructions_than_its_base_is_within_noise() {
    let mut out = Vec::new();

    let found = rises(&words("n", 4_235_400_786.0), &words_base("b", 4_235_391_726.0), false, &mut out).unwrap();

    assert!(found.is_empty());
    assert!(String::from_utf8(out).unwrap().contains("within noise"));
}

#[test]
fn a_program_that_retires_a_tenth_of_a_percent_more_instructions_than_its_base_is_a_rise() {
    let mut out = Vec::new();

    let found = rises(&words("n", 4_239_627_118.0), &words_base("b", 4_235_391_726.0), false, &mut out).unwrap();

    assert_eq!(found.len(), 1);
    assert_eq!(found[0].row, "cli.words_instructions");
    assert!(found[0].line.contains("the commit it builds on"), "{}", found[0].line);
}

#[test]
fn two_rises_of_three_hundredths_of_a_percent_pass_their_bases_and_fail_the_last_release() {
    let release = 4_235_391_726.0;
    let first = release * 1.0003;
    let second = first * 1.0003;
    let mut out = Vec::new();

    let each = [
        rises(&words("first", first), &words_base("release", release), false, &mut out).unwrap(),
        rises(&words("second", second), &words_base("first", first), false, &mut out).unwrap(),
    ];
    let together =
        rises_since(&words("second", second), &words_base("release", release), "the last release", &mut out).unwrap();

    assert!(each.iter().all(Vec::is_empty));
    assert_eq!(together.len(), 1);
    assert!(together[0].line.contains("the last release"), "{}", together[0].line);
}

#[test]
fn a_change_that_counts_what_its_base_counted_is_no_rise_though_older_commits_counted_less() {
    let folder = tempfile::tempdir().unwrap();
    let database = folder.path().join("sharp-perf.sqlite");
    for (commit, value) in [("old", 39_500.0), ("older", 39_484.0), ("base", 41_000.0)] {
        add(&database, &[written(folder.path(), &counted(commit, value))]).unwrap();
    }
    let base = at(&database, Suite::Request, "base").unwrap().unwrap();
    let mut out = Vec::new();

    let found = rises(&counted("n", 41_005.0), &base, false, &mut out).unwrap();

    assert!(found.is_empty(), "{}", String::from_utf8(out).unwrap());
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

fn past_of(counted: &Counted) -> Past {
    Past { commit: "p".to_owned(), metrics: counted.metrics.clone() }
}

#[test]
fn a_law_is_a_rise_past_its_bar_and_six_thousand_heartbeats_above_its_base() {
    let before = with_laws("p", &[("Small", 2, true), ("Large", 400, true)]);
    let mut out = Vec::new();

    let found = rises(&with_laws("n", &[("Small", 7, true), ("Large", 444, true)]), &past_of(&before), false, &mut out)
        .unwrap();
    assert!(found.iter().all(|rise| rise.row != "compiler.law.Small"), "5 above is noise");
    assert!(found.iter().any(|rise| rise.row == "compiler.law.Large"), "44 above is 1.11 times and past 6");
}

#[test]
fn a_law_no_longer_proved_or_no_longer_judged_is_a_rise() {
    let before = with_laws("p", &[("A", 100, true), ("B", 100, true)]);
    let mut out = Vec::new();

    let found = rises(&with_laws("n", &[("A", 100, false)]), &past_of(&before), true, &mut out).unwrap();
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

fn collect_project(folder: &Path, project: &Path) -> anyhow::Result<Counted> {
    let path = format!("{}:{}", folder.join("bin").display(), std::env::var("PATH").unwrap());
    // SAFETY: no other test of this binary reads or writes the environment.
    unsafe { std::env::set_var("PATH", path) };
    collect(
        &Compiler {
            sharp: folder.join("sharp"),
            project: Some(project.to_owned()),
            edit: Some("a".to_owned()),
            scenarios: vec!["feedback".to_owned()],
            refused: 0,
        },
        "abc",
    )
}

#[test]
fn a_project_is_prepared_once_and_counted_in_a_copy_beside_it() {
    let folder = tempfile::tempdir().unwrap();
    let project = stub_project(folder.path());

    let counted = collect_project(folder.path(), &project).unwrap();
    let copies = |folder: &Path| -> Vec<String> {
        std::fs::read_dir(folder)
            .unwrap()
            .filter_map(|entry| entry.ok().map(|entry| entry.file_name().to_string_lossy().into_owned()))
            .filter(|name| name.starts_with("project-prepared-") && name.len() == "project-prepared-".len() + 12)
            .collect()
    };
    let prepared = copies(folder.path());
    let again = collect_project(folder.path(), &project).unwrap();

    assert!(counted.metrics.contains_key("feedback_wall_s"));
    assert_eq!(counted.metrics["law.App.Money.sum"].value, 10.0);
    assert_eq!(again.metrics["law.App.Money.sum"].value, 10.0);
    assert_eq!(prepared.len(), 1, "{prepared:?}");
    assert_eq!(copies(folder.path()), prepared);
}
