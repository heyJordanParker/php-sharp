use indoc::indoc;
use mago_linter::integration::Integration;
use mago_linter::rule::FunctionNameRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    fn drupal(s: &mut Settings) {
        s.integrations.insert(Integration::Drupal);
    }

    test_lint_success! {
        name = drupal_hook_documentation_allowed,
        rule = FunctionNameRule,
        filename = "modules/example/example.api.php",
        settings = drupal,
        code = indoc! {r#"
            <?php

            function hook_ENTITY_TYPE_insert($entity) {
            }
        "#}
    }

    test_lint_failure! {
        name = drupal_hook_documentation_flagged_outside_api_files,
        rule = FunctionNameRule,
        filename = "modules/example/example.module",
        count = 1,
        settings = drupal,
        code = indoc! {r#"
            <?php

            function hook_ENTITY_TYPE_insert($entity) {
            }
        "#}
    }

    test_lint_failure! {
        name = other_api_file_names_still_flagged,
        rule = FunctionNameRule,
        filename = "modules/example/example.api.php",
        count = 1,
        settings = drupal,
        code = indoc! {r#"
            <?php

            function Example_HELPER() {
            }
        "#}
    }

    test_lint_failure! {
        name = drupal_hook_documentation_flagged_without_the_integration,
        rule = FunctionNameRule,
        filename = "modules/example/example.api.php",
        count = 1,
        code = indoc! {r#"
            <?php

            function hook_ENTITY_TYPE_insert($entity) {
            }
        "#}
    }
