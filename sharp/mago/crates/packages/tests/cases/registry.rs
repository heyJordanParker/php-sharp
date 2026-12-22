use mago_packages::login::Logins;
use mago_packages::source::Registry;
use mago_packages::source::SourceError;
use mago_packages::version::Version;

use super::serve::cache;
use super::serve::serve;

fn files(files: &[(&str, u16, &str)]) -> Vec<(String, u16, String)> {
    files.iter().map(|&(path, status, body)| (path.to_owned(), status, body.to_owned())).collect()
}

const PACKAGIST: &[(&str, u16, &str)] = &[
    (
        "/packages.json",
        200,
        r#"{"packages":[],"metadata-url":"/p2/%package%.json","security-advisories":{"api-url":"/api/advisories/"}}"#,
    ),
    (
        "/p2/acme/log.json",
        200,
        r#"{"minified":"composer/2.0","packages":{"acme/log":[
            {"version":"v2.0.0","version_normalized":"2.0.0.0","time":"2024-03-01T10:00:00+00:00",
             "require":{"acme/clock":"^1.0"},"replace":{"acme/old-log":"self.version"}},
            {"version":"v1.1.0","version_normalized":"1.1.0.0","time":"2023-03-01T10:00:00+00:00",
             "replace":"__unset"},
            {"version":"v1.0.0","version_normalized":"1.0.0.0","time":"2022-03-01T10:00:00+00:00"}]}}"#,
    ),
    (
        "/p2/acme/log~dev.json",
        200,
        r#"{"minified":"composer/2.0","packages":{"acme/log":[{"version":"dev-main","version_normalized":"dev-main"}]}}"#,
    ),
    ("/p2/acme/secret.json", 401, ""),
    (
        "/api/advisories/",
        200,
        r#"{"advisories":{"acme/log":[{"advisoryId":"PKSA-1","cve":"CVE-2024-1","affectedVersions":">=1.0,<1.1"}]}}"#,
    ),
];

#[test]
fn a_registry_gives_every_release_of_a_package_with_what_it_needs_and_when_it_came() {
    let served = serve(files(PACKAGIST));
    let registry = Registry::open(&served.url, cache("releases"), &Logins::none()).unwrap();

    let releases = registry.releases("acme/log", false).unwrap();

    let written: Vec<&str> = releases.iter().map(|release| release.written.as_str()).collect();
    assert_eq!(written, ["v2.0.0", "v1.1.0", "v1.0.0"]);
    assert_eq!(releases[1].links("require").collect::<Vec<_>>(), [("acme/clock", "^1.0")]);
    assert_eq!(releases[1].links("replace").count(), 0);
    assert_eq!(releases[0].released.unwrap().to_rfc3339(), "2024-03-01T10:00:00+00:00");

    let with_branches = registry.releases("acme/log", true).unwrap();
    assert_eq!(with_branches.last().unwrap().version, Version::Branch("main".to_owned()));
}

#[test]
fn a_package_the_registry_lacks_has_no_releases_and_a_refusal_is_an_error() {
    let served = serve(files(PACKAGIST));
    let registry = Registry::open(&served.url, cache("lacks"), &Logins::none()).unwrap();

    assert_eq!(registry.releases("acme/nothing", false).unwrap().len(), 0);
    assert_eq!(registry.releases("../packages", false).unwrap().len(), 0);
    let refused = registry.releases("acme/secret", false).unwrap_err();
    assert!(matches!(refused, SourceError::Refused { logged_in: false, .. }), "{refused}");
}

#[test]
fn a_file_that_did_not_change_is_read_from_the_cache() {
    let served = serve(files(PACKAGIST));
    let cache = cache("unchanged");
    Registry::open(&served.url, cache.clone(), &Logins::none()).unwrap().releases("acme/log", false).unwrap();

    let again = Registry::open(&served.url, cache, &Logins::none()).unwrap().releases("acme/log", false).unwrap();

    assert_eq!(again.len(), 3);
    assert!(served.requests.lock().unwrap().last().unwrap().to_ascii_lowercase().contains("if-modified-since"));
}

#[test]
fn a_registry_names_the_versions_each_vulnerability_affects() {
    let served = serve(files(PACKAGIST));
    let registry = Registry::open(&served.url, cache("advisories"), &Logins::none()).unwrap();

    let advisories = registry.advisories(&["acme/log"]).unwrap();

    let advisory = &advisories["acme/log"][0];
    assert_eq!((advisory.id.as_str(), advisory.cve.as_deref()), ("PKSA-1", Some("CVE-2024-1")));
    assert!(advisory.affected.contains(&Version::parse("1.0.0").unwrap()));
    assert!(!advisory.affected.contains(&Version::parse("1.1.0").unwrap()));
}

const PRIVATE: &[(&str, u16, &str)] = &[(
    "/repo/packages.json",
    200,
    r#"{"packages":{"acme/billing":{"2.1.0":{"version":"2.1.0"},"dev-main":{"version":"dev-main"}}}}"#,
)];

#[test]
fn a_private_registry_may_list_its_packages_in_one_file_and_gets_the_token() {
    let served = serve(files(PRIVATE));
    let file = cache("private-login").join("auth.json");
    let private = Logins::new(&[("SHARP_AUTH_FILE".into(), file.into_os_string())].into(), "acme/shop");
    private
        .save(
            &mago_packages::login::host(&served.url).unwrap(),
            &mago_packages::login::Login::Token("s3cret".to_owned()),
        )
        .unwrap();
    let registry = Registry::open(&format!("{}/repo/", served.url), cache("private"), &private).unwrap();

    let releases = registry.releases("acme/billing", false).unwrap();

    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].released, None);
    assert_eq!(registry.releases("acme/billing", true).unwrap().len(), 2);
    assert_eq!(registry.advisories(&["acme/billing"]).unwrap().len(), 0);
    assert!(served.requests.lock().unwrap()[0].to_ascii_lowercase().contains("authorization: bearer s3cret"));
}
