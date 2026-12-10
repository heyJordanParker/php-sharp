use indoc::indoc;
use mago_linter::rule::DisallowedTypeEntry;
use mago_linter::rule::DisallowedTypeInstantiationRule;
use mago_linter::settings::Settings;
use mago_reporting::Level;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = allowed_types_not_flagged,
        rule = DisallowedTypeInstantiationRule,
        code = indoc! {r"
            <?php

            $dateTime = new DateTime();
            $stdClass = new stdClass();
            $exception = new Exception('error');
        "}
    }

    test_lint_success! {
        name = different_class_same_short_name,
        rule = DisallowedTypeInstantiationRule,
        settings = |s: &mut Settings| {
            s.rules.disallowed_type_instantiation.config.types = vec![
                DisallowedTypeEntry::Simple("HttpService\\Client".to_string()),
            ];
        },
        code = indoc! {r"
            <?php

            namespace App;

            class Client {}

            // This should NOT be flagged (different class than HttpService\Client)
            $myClient = new Client();
        "}
    }

    test_lint_failure! {
        name = disallow_type_simple_string,
        rule = DisallowedTypeInstantiationRule,
        settings = |s: &mut Settings| {
            s.rules.disallowed_type_instantiation.config.types = vec![
                DisallowedTypeEntry::Simple("HttpService\\Client".to_string()),
            ];
        },
        code = indoc! {r"
            <?php

            use HttpService\Client;

            $client = new Client();
        "}
    }

    test_lint_failure! {
        name = disallow_type_with_help,
        rule = DisallowedTypeInstantiationRule,
        settings = |s: &mut Settings| {
            s.rules.disallowed_type_instantiation.config.types = vec![
                DisallowedTypeEntry::Advanced {
                    name: "HttpService\\Client".to_string(),
                    help: Some("Use ClientProvider::getClient() instead".to_string()),
                    level: None,
                },
            ];
        },
        code = indoc! {r"
            <?php

            use HttpService\Client;

            $client = new Client();
        "}
    }

    test_lint_failure! {
        name = disallow_type_with_level_override,
        rule = DisallowedTypeInstantiationRule,
        settings = |s: &mut Settings| {
            s.rules.disallowed_type_instantiation.config.types = vec![
                DisallowedTypeEntry::Advanced {
                    name: "HttpService\\Client".to_string(),
                    help: None,
                    level: Some(Level::Error),
                },
            ];
        },
        code = indoc! {r"
            <?php

            use HttpService\Client;

            $client = new Client();
        "}
    }

    test_lint_failure! {
        name = disallow_fully_qualified_name,
        rule = DisallowedTypeInstantiationRule,
        settings = |s: &mut Settings| {
            s.rules.disallowed_type_instantiation.config.types = vec![
                DisallowedTypeEntry::Simple("HttpService\\Client".to_string()),
            ];
        },
        code = indoc! {r"
            <?php

            $client = new \HttpService\Client();
        "}
    }

    test_lint_failure! {
        name = case_insensitive_matching,
        rule = DisallowedTypeInstantiationRule,
        count = 3,
        settings = |s: &mut Settings| {
            s.rules.disallowed_type_instantiation.config.types = vec![
                DisallowedTypeEntry::Simple("HttpService\\Client".to_string()),
            ];
        },
        code = indoc! {r"
            <?php

            use HttpService\Client;

            $a = new Client();
            $b = new client();
            $c = new CLIENT();
        "}
    }

    test_lint_failure! {
        name = multiple_disallowed_types,
        rule = DisallowedTypeInstantiationRule,
        count = 2,
        settings = |s: &mut Settings| {
            s.rules.disallowed_type_instantiation.config.types = vec![
                DisallowedTypeEntry::Simple("HttpService\\Client".to_string()),
                DisallowedTypeEntry::Advanced {
                    name: "DatabaseConnection".to_string(),
                    help: Some("Use DatabaseFactory::create() instead".to_string()),
                    level: None,
                },
            ];
        },
        code = indoc! {r"
            <?php

            use HttpService\Client;

            $client = new Client();
            $db = new \DatabaseConnection('localhost', 'user', 'pass');
        "}
    }

    test_lint_failure! {
        name = disallow_in_namespace_context,
        rule = DisallowedTypeInstantiationRule,
        settings = |s: &mut Settings| {
            s.rules.disallowed_type_instantiation.config.types = vec![
                DisallowedTypeEntry::Simple("HttpService\\Client".to_string()),
            ];
        },
        code = indoc! {r"
            <?php

            namespace App\Services;

            use HttpService\Client;

            class MyService {
                public function create() {
                    return new Client();
                }
            }
        "}
    }

    test_lint_failure! {
        name = disallow_with_constructor_arguments,
        rule = DisallowedTypeInstantiationRule,
        settings = |s: &mut Settings| {
            s.rules.disallowed_type_instantiation.config.types = vec![
                DisallowedTypeEntry::Simple("DatabaseConnection".to_string()),
            ];
        },
        code = indoc! {r"
            <?php

            $db = new \DatabaseConnection('localhost', 'user', 'password');
        "}
    }

    test_lint_failure! {
        name = disallow_without_parentheses,
        rule = DisallowedTypeInstantiationRule,
        settings = |s: &mut Settings| {
            s.rules.disallowed_type_instantiation.config.types = vec![
                DisallowedTypeEntry::Simple("stdClass".to_string()),
            ];
        },
        code = indoc! {r"
            <?php

            $obj = new stdClass;
        "}
    }
