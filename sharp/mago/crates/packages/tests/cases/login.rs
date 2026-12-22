use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::Path;

use mago_packages::login::Login;
use mago_packages::login::Logins;
use mago_packages::source::Registry;

use super::serve::cache;
use super::serve::serve;

const EMPTY: &str = r#"{"packages": []}"#;

fn environment(pairs: &[(&str, &Path)]) -> BTreeMap<OsString, OsString> {
    pairs.iter().map(|&(name, value)| (name.into(), value.as_os_str().to_owned())).collect()
}

/// The logins of a `SHARP_AUTH_FILE` of this test's own, which touch no keychain.
fn logins(test: &str) -> Logins {
    Logins::new(&environment(&[("SHARP_AUTH_FILE", &cache(test).join("auth.json"))]), "acme/shop")
}

fn host(url: &str) -> String {
    mago_packages::login::host(url).unwrap()
}

fn refusal(url: &str, test: &str, logins: &Logins) -> String {
    Registry::open(url, cache(test), logins).map(|_| ()).unwrap_err().to_string()
}

#[test]
fn a_token_is_sent_as_bearer_and_a_password_as_basic() {
    for (test, login, header) in [
        ("login-bearer", Login::Token("s3cret".to_owned()), "authorization: bearer s3cret"),
        (
            "login-basic",
            Login::Basic { username: "ada".to_owned(), password: "pass".to_owned() },
            "authorization: basic ywrhonbhc3m=",
        ),
    ] {
        let served = serve(vec![("/packages.json".to_owned(), 200, EMPTY.to_owned())]);
        let logins = logins(test);
        logins.save(&host(&served.url), &login).unwrap();

        Registry::open(&served.url, cache(&format!("{test}-registry")), &logins).unwrap();

        let request = served.requests.lock().unwrap()[0].to_ascii_lowercase();
        assert!(request.contains(header), "{request}");
    }
}

#[test]
fn a_redirect_to_another_host_carries_no_login() {
    let other = serve(vec![("/packages.json".to_owned(), 200, EMPTY.to_owned())]);
    // The same server by another host's name.
    let elsewhere = other.url.replace("127.0.0.1", "localhost");
    let served = serve(vec![("/packages.json".to_owned(), 302, format!("{elsewhere}/packages.json"))]);
    let logins = logins("login-redirect");
    logins.save(&host(&served.url), &Login::Token("s3cret".to_owned())).unwrap();

    Registry::open(&served.url, cache("login-redirect-registry"), &logins).unwrap();

    assert!(served.requests.lock().unwrap()[0].contains("s3cret"));
    let followed = other.requests.lock().unwrap()[0].to_ascii_lowercase();
    assert!(!followed.contains("authorization"), "{followed}");
}

#[test]
fn a_registry_that_refuses_names_the_command_that_logs_in() {
    for status in [401, 403] {
        let served = serve(vec![("/packages.json".to_owned(), status, String::new())]);
        let host = host(&served.url);
        let logins = logins(&format!("login-refused-{status}"));

        assert_eq!(
            refusal(&served.url, "login-refused-registry", &logins),
            format!("{host} refused acme/shop: no login for it. Run: sharp auth login {host}")
        );

        let logins = self::logins(&format!("login-rejected-{status}"));
        logins.save(&host, &Login::Token("s3cret".to_owned())).unwrap();
        assert_eq!(
            refusal(&served.url, "login-rejected-registry", &logins),
            format!("{host} refused acme/shop: this login may not read it.")
        );
    }
}

#[test]
fn sharp_auth_file_is_the_only_file_read_and_only_its_owner_reads_it() {
    let folder = cache("login-file");
    let config = folder.join("config");
    fs::create_dir_all(config.join("sharp")).unwrap();
    fs::write(config.join("sharp/credentials.json"), r#"{"127.0.0.1:1": {"BearerToken": "from-the-config-folder"}}"#)
        .unwrap();
    let file = folder.join("ci/auth.json");
    let named = environment(&[("SHARP_AUTH_FILE", &file), ("XDG_CONFIG_HOME", &config)]);
    let served = serve(vec![("/packages.json".to_owned(), 200, EMPTY.to_owned())]);
    let logins = Logins::new(&named, "acme/shop");

    assert_eq!(logins.save("repo.acme.com", &Login::Token("t".to_owned())).unwrap(), None);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(&file).unwrap()).unwrap(),
        serde_json::json!({ "repo.acme.com": { "BearerToken": "t" } })
    );
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&file).unwrap().permissions()) & 0o777, 0o600);
    Registry::open(&served.url, cache("login-file-registry"), &logins).unwrap();
    assert!(!served.requests.lock().unwrap()[0].to_ascii_lowercase().contains("authorization"));
    assert!(logins.remove("repo.acme.com").unwrap());
    assert!(!logins.remove("repo.acme.com").unwrap());
}
