use indoc::indoc;
use mago_linter::rule::SensitiveParameterRule;
use mago_linter::settings::Settings;
use mago_php_version::PHPVersion;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = password_with_sensitive_parameter_attribute,
        rule = SensitiveParameterRule,
        settings = |s: &mut Settings| s.php_version = PHPVersion::PHP82,
        code = indoc! {r"
            <?php

            function login(string $username, #[SensitiveParameter] string $password): void {
                // ...
            }
        "}
    }

    test_lint_success! {
        name = password_with_fqn_sensitive_parameter_attribute,
        rule = SensitiveParameterRule,
        settings = |s: &mut Settings| s.php_version = PHPVersion::PHP82,
        code = indoc! {r"
            <?php

            function login(string $username, #[\SensitiveParameter] string $password): void {
                // ...
            }
        "}
    }

    test_lint_success! {
        name = non_password_parameter_without_attribute,
        rule = SensitiveParameterRule,
        settings = |s: &mut Settings| s.php_version = PHPVersion::PHP82,
        code = indoc! {r"
            <?php

            function login(string $username, string $email): void {
                // ...
            }
        "}
    }

    test_lint_success! {
        name = boolean_password_parameter,
        rule = SensitiveParameterRule,
        settings = |s: &mut Settings| s.php_version = PHPVersion::PHP82,
        code = indoc! {r"
            <?php

            function policyTest(bool $canChangePassword): void {
                // ...
            }
        "}
    }

    test_lint_success! {
        name = nullable_boolean_password_parameter,
        rule = SensitiveParameterRule,
        settings = |s: &mut Settings| s.php_version = PHPVersion::PHP82,
        code = indoc! {r"
            <?php

            function policyTest(?bool $canChangePassword): void {
                // ...
            }
        "}
    }

    test_lint_success! {
        name = boolean_union_password_parameter,
        rule = SensitiveParameterRule,
        settings = |s: &mut Settings| s.php_version = PHPVersion::PHP82,
        code = indoc! {r"
            <?php

            function policyTest(null|true|false $canChangePassword): void {
                // ...
            }
        "}
    }

    test_lint_failure! {
        name = password_without_attribute,
        rule = SensitiveParameterRule,
        settings = |s: &mut Settings| s.php_version = PHPVersion::PHP82,
        code = indoc! {r"
            <?php

            function login(string $username, string $password): void {
                // ...
            }
        "}
    }

    test_lint_failure! {
        name = untyped_password_parameter,
        rule = SensitiveParameterRule,
        settings = |s: &mut Settings| s.php_version = PHPVersion::PHP82,
        code = indoc! {r"
            <?php

            function login(string $username, $password): void {
                // ...
            }
        "}
    }

    test_lint_failure! {
        name = boolean_string_union_password_parameter,
        rule = SensitiveParameterRule,
        settings = |s: &mut Settings| s.php_version = PHPVersion::PHP82,
        code = indoc! {r"
            <?php

            function login(string $username, bool|string $password): void {
                // ...
            }
        "}
    }

    test_lint_failure! {
        name = multiple_password_params_without_attribute,
        rule = SensitiveParameterRule,
        count = 2,
        settings = |s: &mut Settings| s.php_version = PHPVersion::PHP82,
        code = indoc! {r"
            <?php

            function changePassword(string $oldPassword, string $newPassword): void {
                // ...
            }
        "}
    }

    test_lint_failure! {
        name = password_without_attribute_on_php83,
        rule = SensitiveParameterRule,
        settings = |s: &mut Settings| s.php_version = PHPVersion::PHP83,
        code = indoc! {r"
            <?php

            function login(string $username, string $password): void {
                // ...
            }
        "}
    }

    test_lint_failure! {
        name = password_without_attribute_on_php84,
        rule = SensitiveParameterRule,
        settings = |s: &mut Settings| s.php_version = PHPVersion::PHP84,
        code = indoc! {r"
            <?php

            function login(string $username, string $password): void {
                // ...
            }
        "}
    }
