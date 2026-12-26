use mago_packages::lock::Lock;
use mago_packages::lock::hash;
use mago_packages::solve::Listed;
use mago_packages::solve::Request;

use super::serve::cache;

const LOCK: &str = "\
version: 1
environments:
  default: {packages: [composer: psr/log]}
packages:
- composer: psr/log
  version: 3.0.2
  url: https://api.github.com/repos/php-fig/log/zipball/f16e1d5
  h1: h1:5aqjPnrUzFGFGOZS90NZGMg+8DT6NZtTcx4QUB621oI=
";

const TWO: &str = "\
version: 1
environments:
  default: {packages: [composer: monolog/monolog, composer: psr/log]}
packages:
- composer: monolog/monolog
  version: 3.14.0
  channel: https://repo.acme.com
  url: https://repo.acme.com/monolog.zip
  h1: h1:a=
  require: {psr/log: '^2.0 || ^3.0'}
- composer: psr/log
  version: 3.0.2
  url: https://repo.acme.com/log.zip
  h1: h1:b=
";

fn request(requires: &[(&str, &str, Option<&str>)]) -> Request {
    let requires = requires
        .iter()
        .map(|&(name, range, channel)| Listed {
            name: name.to_owned(),
            range: range.to_owned(),
            channel: channel.map(str::to_owned),
            feature: None,
            platform: None,
        })
        .collect();

    Request { project: "acme/shop".to_owned(), requires, ..Request::default() }
}

#[test]
fn a_lock_reads_back_what_it_writes() {
    let lock = Lock::parse(LOCK).unwrap();

    assert_eq!(lock.packages[0].name, "psr/log");
    assert_eq!(lock.packages[0].h1, "h1:5aqjPnrUzFGFGOZS90NZGMg+8DT6NZtTcx4QUB621oI=");
    let text = lock.text().unwrap();
    assert_eq!(Lock::parse(&text).unwrap(), lock);
    assert!(text.contains("- composer: psr/log\n  version: 3.0.2\n  url: "), "{text}");
    assert_eq!(Lock::parse(&Lock::new(lock.packages.clone()).text().unwrap()).unwrap(), lock);
}

#[test]
fn a_lock_of_another_form_is_refused() {
    let error = Lock::parse(&LOCK.replace("version: 1\n", "version: 3\n")).unwrap_err();

    assert_eq!(error, "sharp.lock is version 3, and this sharp reads version 2. Update sharp.");
}

#[test]
fn a_lock_answers_a_project_until_what_it_asks_changes() {
    let lock = Lock::parse(TWO).unwrap();
    let acme = Some("https://repo.acme.com");
    let monolog = ("monolog/monolog", "^3.0", acme);

    assert!(lock.satisfies(&request(&[monolog])));
    assert!(lock.satisfies(&request(&[monolog, ("psr/log", "^3.0", None)])));
    assert!(!lock.satisfies(&request(&[("monolog/monolog", "^4.0", acme)])), "a range changed");
    assert!(!lock.satisfies(&request(&[monolog, ("psr/clock", "^1.0", None)])), "a package was added");
    assert!(!lock.satisfies(&request(&[("psr/log", "^3.0", None)])), "a package was removed");
    assert!(!lock.satisfies(&request(&[("monolog/monolog", "^3.0", None)])), "a pin changed");
    let mut overridden = request(&[monolog]);
    overridden.overrides = vec![("psr/log".to_owned(), "3.0.1".to_owned())];
    assert!(!lock.satisfies(&overridden), "an override changed");
}

#[test]
fn the_hash_of_a_package_names_its_files_and_nothing_else() {
    let folder = cache("hash");
    std::fs::create_dir_all(folder.join("src")).unwrap();
    std::fs::write(folder.join("a.txt"), "hello\n").unwrap();
    std::fs::write(folder.join("src/b.php"), "<?php\n").unwrap();

    assert_eq!(hash(&folder).unwrap(), "h1:XMl/hrTxYfINmnkXZcdMSHTCzDboqpjCzvcXJd++HiQ=");

    std::fs::write(folder.join("src/b.php"), "<?php \n").unwrap();
    assert_ne!(hash(&folder).unwrap(), "h1:XMl/hrTxYfINmnkXZcdMSHTCzDboqpjCzvcXJd++HiQ=");
}

#[test]
fn a_lock_names_the_feature_and_is_old_when_a_package_moves_between_the_tables() {
    let lock = Lock::parse(&LOCK.replace("  version: 3.0.2\n", "  version: 3.0.2\n  features: [test]\n")).unwrap();
    let mut project = request(&[("psr/log", "^3.0", None)]);
    assert!(!lock.satisfies(&project), "the package moved to [dependencies]");

    project.requires[0].feature = Some("test".to_owned());
    assert!(lock.satisfies(&project));
    assert_eq!(Lock::parse(&lock.text().unwrap()).unwrap().packages[0].features, ["test"]);
}
