use mago_packages::lock::Lock;
use mago_packages::solve::Listed;
use mago_packages::why::why;

const LOCK: &str = "\
version: 1
environments:
  default: {packages: [composer: monolog/monolog, composer: psr/log]}
packages:
- composer: monolog/monolog
  version: 3.14.0
  url: https://acme.test/monolog.zip
  h1: h1:monolog
  require: {psr/log: ^2.0 || ^3.0}
- composer: psr/log
  version: 3.0.2
  url: https://acme.test/log.zip
  h1: h1:log
";

fn lines(listed: &[(&str, &str)], name: &str) -> Option<Vec<String>> {
    let listed: Vec<Listed> = listed
        .iter()
        .map(|&(name, range)| Listed {
            name: name.to_owned(),
            range: range.to_owned(),
            channel: None,
            feature: None,
            platform: None,
        })
        .collect();

    why("acme/shop", &listed, &Lock::parse(LOCK).unwrap(), "linux-64", name)
}

#[test]
fn each_way_to_a_package_is_a_chain_from_the_project() {
    let listed = [("monolog/monolog", "^3.0"), ("psr/log", "^3.0")];

    assert_eq!(
        lines(&listed, "psr/log").unwrap(),
        ["acme/shop > psr/log ^3.0", "acme/shop > monolog/monolog 3.14.0", "  > psr/log ^2.0 || ^3.0"]
    );
    assert_eq!(lines(&listed, "monolog/monolog").unwrap(), ["acme/shop > monolog/monolog ^3.0"]);
    assert_eq!(lines(&listed, "nope/nope"), None);
}
