use indoc::indoc;
use mago_linter::rule::NoLiteralPasswordRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

test_lint_success! {
    name = allow_cli_flags,
    rule = NoLiteralPasswordRule,
    code = indoc! {r"
            <?php

            $arg = '--password';

            if ($arg === '--password' || $arg === '-p') {
                // do something
            }
        "}
}

test_lint_success! {
    name = allow_a_cast_named_in_a_casts_method,
    rule = NoLiteralPasswordRule,
    code = indoc! {r"
            <?php

            class User
            {
                protected function casts(): array
                {
                    return ['email_verified_at' => 'datetime', 'password' => 'hashed'];
                }
            }
        "}
}

test_lint_success! {
    name = allow_a_cast_named_in_a_casts_property,
    rule = NoLiteralPasswordRule,
    code = indoc! {r"
            <?php

            class User
            {
                protected $casts = ['password' => 'hashed'];
            }
        "}
}

test_lint_failure! {
    name = refuse_a_password_in_a_returned_array,
    rule = NoLiteralPasswordRule,
    code = indoc! {r"
            <?php

            return ['password' => 'hunter2'];
        "}
}

test_lint_failure! {
    name = refuse_a_password_in_another_method_and_property,
    rule = NoLiteralPasswordRule,
    count = 2,
    code = indoc! {r"
            <?php

            class Connection
            {
                protected $options = ['password' => 'hunter2'];

                public function options(): array
                {
                    return ['password' => 'hunter2'];
                }
            }
        "}
}

test_lint_failure! {
    name = refuse_a_password_assigned_in_a_casts_method,
    rule = NoLiteralPasswordRule,
    code = indoc! {r"
            <?php

            class User
            {
                protected function casts(): array
                {
                    $password = 'hunter2';

                    return [];
                }
            }
        "}
}
