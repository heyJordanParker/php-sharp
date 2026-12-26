use chrono::TimeDelta;
use mago_packages::login::Logins;
use mago_packages::solve::Channel;
use mago_packages::solve::Chosen;
use mago_packages::solve::Cutoff;
use mago_packages::solve::Listed;
use mago_packages::solve::Prerelease;
use mago_packages::solve::Priority;
use mago_packages::solve::Request;
use mago_packages::solve::SolveError;
use mago_packages::solve::Strategy;
use mago_packages::solve::solve;
use mago_packages::source::Registry;
use mago_packages::version::Version;
use serde_json::Value;
use serde_json::json;

use super::serve::cache;
use super::serve::serve;

/// A channel serving `packages`, a map of each package's releases by version.
fn channel(test: &str, packages: Value) -> Channel {
    let listed: serde_json::Map<String, Value> = packages
        .as_object()
        .unwrap()
        .iter()
        .map(|(name, versions)| {
            let versions = versions.as_object().unwrap().iter().map(|(version, fields)| {
                let mut fields = fields.as_object().unwrap().clone();
                fields.insert("version".to_owned(), json!(version));

                (version.clone(), Value::Object(fields))
            });

            (name.clone(), Value::Object(versions.collect()))
        })
        .collect();
    let body = json!({ "packages": listed }).to_string();
    let served = serve(vec![("/packages.json".to_owned(), 200, body)]);
    let registry = Registry::open(&served.url, cache(test), &Logins::none()).unwrap();

    Channel { name: test.to_owned(), registry, cutoff: None }
}

fn request(requires: &[(&str, &str)]) -> Request {
    let requires = requires
        .iter()
        .map(|&(name, range)| Listed {
            name: name.to_owned(),
            range: range.to_owned(),
            channel: None,
            feature: None,
            platform: None,
        })
        .collect();

    Request { project: "acme/shop".to_owned(), requires, ..Request::default() }
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|&(a, b)| (a.to_owned(), b.to_owned())).collect()
}

fn picked(chosen: &[Chosen]) -> Vec<String> {
    chosen.iter().map(|chosen| format!("{} {}", chosen.name, chosen.release.written)).collect()
}

fn answer(request: &Request, channels: &[Channel]) -> Vec<String> {
    picked(&solve(request, channels).unwrap_or_else(|error| panic!("{error}")))
}

fn logs() -> Value {
    json!({
        "psr/log": { "1.1.4": {}, "2.0.0": {}, "3.0.0": {}, "3.0.2": {}, "4.0.0-beta1": {} },
        "monolog/monolog": {
            "2.9.0": { "require": { "psr/log": "^1.0 || ^2.0" } },
            "3.14.0": { "require": { "psr/log": "^2.0 || ^3.0", "php": ">=8.1" } },
        },
    })
}

fn engine() -> Vec<(String, Version)> {
    vec![("php".to_owned(), Version::parse("8.5.0").unwrap())]
}

#[test]
fn the_highest_stable_versions_that_fit_each_other_are_picked() {
    let channels = [channel("highest", logs())];
    let mut request = request(&[("monolog/monolog", "*")]);
    request.platform = engine();

    assert_eq!(answer(&request, &channels), ["monolog/monolog 3.14.0", "psr/log 3.0.2"]);
}

#[test]
fn a_release_the_engine_cannot_run_is_left_out() {
    let channels = [channel("platform", logs())];
    let mut request = request(&[("monolog/monolog", "*")]);
    request.platform = vec![("php".to_owned(), Version::parse("8.0.0").unwrap())];

    assert_eq!(answer(&request, &channels), ["monolog/monolog 2.9.0", "psr/log 2.0.0"]);
}

#[test]
fn nothing_that_fits_names_the_package_and_everyone_who_asks_for_it() {
    let channels = [channel("nofit", logs())];
    let mut request = request(&[("monolog/monolog", "^3.0"), ("psr/log", "^1.1")]);
    request.platform = engine();

    let error = solve(&request, &channels).unwrap_err();

    assert_eq!(
        error.to_string(),
        "no version of psr/log fits:\n  acme/shop asks for ^1.1\n  monolog/monolog 3.14.0 asks for ^2.0 || ^3.0\n  \
         Change one, or force a version in [dependency-overrides]."
    );
}

#[test]
fn an_override_replaces_what_packages_ask_and_a_constraint_only_limits() {
    let channels = [channel("override", logs())];
    let mut forced = request(&[("monolog/monolog", "^3.0")]);
    forced.platform = engine();
    forced.overrides = pairs(&[("psr/log", "1.1.4")]);
    assert_eq!(answer(&forced, &channels), ["monolog/monolog 3.14.0", "psr/log 1.1.4"]);

    let mut limited = request(&[("monolog/monolog", "^3.0")]);
    limited.platform = engine();
    limited.constraints = pairs(&[("psr/log", "<3.0.2"), ("acme/unused", "^1.0")]);
    assert_eq!(answer(&limited, &channels), ["monolog/monolog 3.14.0", "psr/log 3.0.0"]);
}

#[test]
fn a_locked_version_is_kept_while_it_fits() {
    let channels = [channel("locked", logs())];
    let mut request = request(&[("psr/log", "^3.0")]);
    request.locked = vec![("psr/log".to_owned(), Version::parse("3.0.0").unwrap())];
    assert_eq!(answer(&request, &channels), ["psr/log 3.0.0"]);

    request.requires[0].range = "^2.0".to_owned();
    assert_eq!(answer(&request, &channels), ["psr/log 2.0.0"]);
}

#[test]
fn each_prerelease_mode_takes_the_prereleases_it_names() {
    let channels = [channel(
        "prerelease",
        json!({
            "acme/mixed": { "1.0.0": {}, "2.0.0-beta1": {} },
            "acme/beta-only": { "1.0.0-beta1": {} },
        }),
    )];
    let pick = |mode, name: &str, range: &str| {
        let mut request = request(&[(name, range)]);
        request.prerelease = mode;

        solve(&request, &channels).map(|chosen| picked(&chosen).join(", ")).ok()
    };
    let beta_only = Some("acme/beta-only 1.0.0-beta1".to_owned());
    let stable = Some("acme/mixed 1.0.0".to_owned());
    let beta = Some("acme/mixed 2.0.0-beta1".to_owned());

    assert_eq!(pick(Prerelease::default(), "acme/beta-only", "*"), beta_only);
    assert_eq!(pick(Prerelease::default(), "acme/mixed", "*"), stable);
    assert_eq!(pick(Prerelease::default(), "acme/mixed", "^2.0@beta"), beta);
    assert_eq!(pick(Prerelease::default(), "acme/mixed", "^2.0"), None);
    assert_eq!(pick(Prerelease::Disallow, "acme/beta-only", "*"), None);
    assert_eq!(pick(Prerelease::Allow, "acme/mixed", "*"), beta);
    assert_eq!(pick(Prerelease::IfNecessary, "acme/beta-only", "*"), beta_only);
    assert_eq!(pick(Prerelease::IfNecessary, "acme/mixed", "^2.0@beta"), None);
    assert_eq!(pick(Prerelease::Explicit, "acme/mixed", "^2.0@beta"), beta);
    assert_eq!(pick(Prerelease::Explicit, "acme/beta-only", "*"), None);
}

#[test]
fn each_strategy_picks_the_end_of_the_range_it_names() {
    let channels = [channel("strategy", logs())];
    let pick = |strategy| {
        let mut request = request(&[("monolog/monolog", "*")]);
        request.platform = engine();
        request.strategy = strategy;

        answer(&request, &channels)
    };

    assert_eq!(pick(Strategy::Lowest), ["monolog/monolog 2.9.0", "psr/log 1.1.4"]);
    assert_eq!(pick(Strategy::LowestDirect), ["monolog/monolog 2.9.0", "psr/log 2.0.0"]);
}

#[test]
fn a_replaced_package_is_never_installed_beside_its_replacement() {
    let channels = [channel(
        "replace",
        json!({
            "acme/framework": { "2.0.0": { "replace": { "acme/support": "self.version" } } },
            "acme/support": { "2.0.0": {}, "2.1.0": {} },
            "acme/tool": { "1.0.0": { "require": { "acme/support": "^2.0" } } },
        }),
    )];

    let chosen = answer(&request(&[("acme/framework", "^2.0"), ("acme/tool", "^1.0")]), &channels);

    assert_eq!(chosen, ["acme/framework 2.0.0", "acme/tool 1.0.0"]);

    // The replacement stands for 2.0.0 alone, and 2.1.0 is the package itself, which may not sit beside it.
    let beside = solve(&request(&[("acme/framework", "^2.0"), ("acme/support", "^2.1")]), &channels);
    assert!(matches!(beside, Err(SolveError::NoFit { .. })), "{beside:?}");
}

#[test]
fn a_provided_name_is_satisfied_by_its_provider_and_a_conflict_is_kept_apart() {
    let channels = [channel(
        "provide",
        json!({
            "acme/client": { "1.0.0": { "require": { "acme/http-implementation": "1.0" } } },
            "acme/curl": {
                "1.0.0": { "provide": { "acme/http-implementation": "1.0" } },
                "2.0.0": { "provide": { "acme/http-implementation": "1.0" }, "conflict": { "acme/proxy": "<2.0" } },
            },
            "acme/proxy": { "1.0.0": {} },
        }),
    )];

    let chosen = answer(&request(&[("acme/client", "^1.0"), ("acme/curl", "*"), ("acme/proxy", "^1.0")]), &channels);

    assert_eq!(chosen, ["acme/client 1.0.0", "acme/curl 1.0.0", "acme/proxy 1.0.0"]);
}

#[test]
fn channel_priority_and_a_pin_decide_where_a_package_comes_from() {
    let channels = [
        channel("first", json!({ "acme/a": { "1.0.0": {} } })),
        channel("second", json!({ "acme/a": { "1.1.0": {}, "2.0.0": {} } })),
    ];
    let pick = |priority, range: &str, pin: Option<&str>| {
        let mut request = request(&[("acme/a", range)]);
        request.priority = priority;
        request.requires[0].channel = pin.map(str::to_owned);

        solve(&request, &channels)
            .map(|chosen| format!("{} {}", chosen[0].channel.as_deref().unwrap(), chosen[0].release.written))
            .ok()
    };
    let from = |channel: &str, version: &str| Some(format!("{channel} {version}"));

    assert_eq!(pick(Priority::Strict, "*", None), from("first", "1.0.0"));
    assert_eq!(pick(Priority::Strict, "^2.0", None), None);
    assert_eq!(pick(Priority::Flexible, "*", None), from("first", "1.0.0"));
    assert_eq!(pick(Priority::Flexible, "^2.0", None), from("second", "2.0.0"));
    assert_eq!(pick(Priority::Disabled, "*", None), from("second", "2.0.0"));
    assert_eq!(pick(Priority::Strict, "*", Some("second")), from("second", "2.0.0"));
}

fn week_before(now: &str) -> Cutoff {
    Cutoff::Age { age: TimeDelta::days(7), now: now.parse().unwrap() }
}

#[test]
fn a_cutoff_holds_back_newer_releases_and_needs_dates_to_do_it() {
    let dated = json!({ "acme/a": {
        "1.0.0": { "time": "2024-01-01T00:00:00+00:00" },
        "1.1.0": { "time": "2024-06-01T00:00:00+00:00" },
    } });
    let mut channels = [channel("dated", dated)];
    channels[0].cutoff = Some(week_before("2024-03-08T00:00:00Z"));
    assert_eq!(answer(&request(&[("acme/a", "^1.0")]), &channels), ["acme/a 1.0.0"]);

    let mut channels = [channel("undated", json!({ "acme/a": { "1.0.0": {} } }))];
    channels[0].name = "https://repo.acme.com".to_owned();
    channels[0].cutoff = Some(week_before("2024-03-08T00:00:00Z"));
    let error = solve(&request(&[("acme/a", "^1.0")]), &channels).unwrap_err();
    assert_eq!(
        error.to_string(),
        "https://repo.acme.com gives no release dates, so exclude-newer can't hold there.\n  Write it as { channel = \
         \"https://repo.acme.com\", exclude-newer = false }."
    );
}

#[test]
fn a_version_with_a_known_vulnerability_is_picked_only_when_the_project_lists_it() {
    let served = serve(vec![
        (
            "/packages.json".to_owned(),
            200,
            json!({
                "packages": { "acme/a": { "1.0.0": { "version": "1.0.0" }, "1.1.0": { "version": "1.1.0" } } },
                "security-advisories": { "api-url": "/advisories" },
            })
            .to_string(),
        ),
        (
            "/advisories".to_owned(),
            200,
            r#"{"advisories":{"acme/a":[{"advisoryId":"PKSA-1","cve":"CVE-2026-1234","affectedVersions":">=1.1"}]}}"#
                .to_owned(),
        ),
    ]);
    let registry = Registry::open(&served.url, cache("vulnerable"), &Logins::none()).unwrap();
    let channels = [Channel { name: "packagist".to_owned(), registry, cutoff: None }];
    let mut request = request(&[("acme/a", "^1.0")]);

    assert_eq!(answer(&request, &channels), ["acme/a 1.0.0"]);

    request.ignored_advisories = vec!["CVE-2026-1234".to_owned()];
    assert_eq!(answer(&request, &channels), ["acme/a 1.1.0"]);
}

#[test]
fn a_range_the_project_writes_wrongly_is_refused() {
    let error = solve(&request(&[("psr/log", "latest")]), &[]).unwrap_err();

    assert!(matches!(error, SolveError::Range { .. }));
}

#[test]
fn a_package_only_a_feature_asks_for_names_the_feature() {
    let channels = [channel(
        "feature",
        json!({
            "acme/app": { "1.0.0": { "require": { "acme/shared": "*" } } },
            "acme/shared": { "1.0.0": {} },
            "acme/testing": { "1.0.0": { "require": { "acme/shared": "*", "acme/double-implementation": "*" } } },
            "acme/mock": { "1.0.0": { "provide": { "acme/double-implementation": "1.0" } } },
        }),
    )];
    let mut request = request(&[("acme/app", "*"), ("acme/testing", "*"), ("acme/mock", "*")]);
    request.requires[1].feature = Some("test".to_owned());
    request.requires[2].feature = Some("test".to_owned());

    let chosen = solve(&request, &channels).unwrap();

    let features: Vec<(&str, Vec<&str>)> = chosen
        .iter()
        .map(|chosen| (chosen.name.as_str(), chosen.features.iter().map(String::as_str).collect()))
        .collect();
    assert_eq!(
        features,
        [("acme/app", vec![]), ("acme/mock", vec!["test"]), ("acme/shared", vec![]), ("acme/testing", vec!["test"]),]
    );
}

#[test]
fn what_was_left_out_is_named_with_the_setting_that_holds_it_back() {
    let versions = json!({
        "3.0.0-beta.2": { "version": "3.0.0-beta.2", "time": "2026-01-01T00:00:00+00:00" },
        "3.0.0": { "version": "3.0.0", "time": "2026-01-02T00:00:00+00:00", "require": { "php": ">=9.0" } },
        "3.0.1": { "version": "3.0.1", "time": "2026-01-03T00:00:00+00:00" },
        "3.1.0": { "version": "3.1.0", "time": "2026-12-20T00:00:00+00:00" },
    });
    let advisory = r#"{"advisories":{"acme/forms":[
        {"advisoryId":"PKSA-1","cve":"CVE-2026-1234","affectedVersions":"3.0.1"}]}}"#;
    let listed = json!({
        "packages": { "acme/forms": versions },
        "security-advisories": { "api-url": "/advisories" },
    });
    let served = serve(vec![
        ("/packages.json".to_owned(), 200, listed.to_string()),
        ("/advisories".to_owned(), 200, advisory.to_owned()),
    ]);
    let registry = Registry::open(&served.url, cache("left-out"), &Logins::none()).unwrap();
    let cutoff = Some(week_before("2026-12-22T00:00:00Z"));
    let channels = [Channel { name: "packagist".to_owned(), registry, cutoff }];
    let mut request = request(&[("acme/forms", "^3.0"), ("acme/forms", "^3.0")]);
    request.requires[1].feature = Some("test".to_owned());
    request.prerelease = Prerelease::Disallow;
    request.platform = engine();

    let error = solve(&request, &channels).unwrap_err();

    assert_eq!(
        error.to_string(),
        "no version of acme/forms fits:\n  acme/shop asks for ^3.0\n  acme/shop's test feature asks for ^3.0\n  \
         3.1.0 fits, and exclude-newer holds it back until 2026-12-27. It is set in sharp.toml.\n  \
         3.0.1 fits, and has the known vulnerability CVE-2026-1234. [advisories] ignore = [\"CVE-2026-1234\"] allows \
         it.\n  3.0.0 fits, and needs php >=9.0. This sharp runs packages for php 8.5.\n  \
         3.0.0-beta.2 fits, and is a prerelease. prerelease-mode in sharp.toml is \"disallow\"."
    );

    // The version a project installs today, which `sharp init` keeps, is taken though it has a vulnerability.
    request.held = vec![("acme/forms".to_owned(), Version::parse("v3.0.1").unwrap())];
    request.locked = request.held.clone();

    assert_eq!(solve(&request, &channels).unwrap()[0].release.written, "3.0.1");
}

#[test]
fn a_project_that_asks_twice_for_ranges_that_never_meet_prints_both() {
    let channels = [channel("twice", logs())];
    let mut request = request(&[("psr/log", "^2.0"), ("psr/log", "^3.0")]);
    request.requires[1].feature = Some("test".to_owned());

    let error = solve(&request, &channels).unwrap_err();

    assert_eq!(
        error.to_string(),
        "no version of psr/log fits:\n  acme/shop asks for ^2.0\n  acme/shop's test feature asks for ^3.0\n  \
         Change one, or force a version in [dependency-overrides]."
    );
}

#[test]
fn a_date_in_exclude_newer_is_named_when_it_holds_a_version_back() {
    let dated = json!({ "acme/a": { "1.0.0": { "time": "2026-12-02T00:00:00+00:00" } } });
    let mut channels = [channel("after-date", dated)];
    channels[0].cutoff = Some(Cutoff::Date("2026-12-01T00:00:00Z".parse().unwrap()));

    let error = solve(&request(&[("acme/a", "^1.0")]), &channels).unwrap_err();

    assert_eq!(
        error.to_string(),
        "no version of acme/a fits:\n  acme/shop asks for ^1.0\n  \
         1.0.0 fits, and was released after 2026-12-01, the exclude-newer in sharp.toml."
    );
}

#[test]
fn a_package_no_registry_has_names_each_one_asked() {
    let channels = [channel("missing-one", logs()), channel("missing-two", logs())];

    let error = solve(&request(&[("nope/nope", "*")]), &channels).unwrap_err();
    assert_eq!(error.to_string(), "missing-one and missing-two have no package \"nope/nope\".");

    let error = solve(&request(&[("nope/nope", "*")]), &channels[..1]).unwrap_err();
    assert_eq!(error.to_string(), "missing-one has no package \"nope/nope\".");
}
