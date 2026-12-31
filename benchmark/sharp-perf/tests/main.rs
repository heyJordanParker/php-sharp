//! sharp-perf's integration tests, which run through its library as the command does.

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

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
    let metrics =
        BTreeMap::from([("instructions_per_request".to_owned(), Metric { value, spread: 0.1, bar: Some(1.015) })]);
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

    let found = rises(&counted("n", 39_900.0), &past(&[39_500.0, 39_484.0, 39_531.0]), &mut out).unwrap();

    assert!(found.is_empty());
    assert!(String::from_utf8(out).unwrap().contains("within noise"));
}

#[test]
fn a_count_past_its_bar_is_a_rise_that_one_outlier_in_the_history_does_not_hide() {
    let mut out = Vec::new();

    let found = rises(&counted("n", 41_000.0), &past(&[39_500.0, 39_484.0, 50_000.0]), &mut out).unwrap();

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
