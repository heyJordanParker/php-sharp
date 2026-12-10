use indoc::indoc;
use mago_linter::rule::PreferCastsMethodRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = casts_property,
        rule = PreferCastsMethodRule,
        code = indoc! {r"
            <?php

            class User
            {
                protected $casts = [
                    'options' => 'array',
                ];
            }
        "}
    }

    test_lint_success! {
        name = casts_method,
        rule = PreferCastsMethodRule,
        code = indoc! {r"
            <?php

            class User
            {
                protected function casts(): array
                {
                    return ['options' => 'array'];
                }
            }
        "}
    }

    test_lint_success! {
        name = other_property,
        rule = PreferCastsMethodRule,
        code = indoc! {r"
            <?php

            class User
            {
                protected $fillable = ['name', 'email'];
            }
        "}
    }

    test_lint_success! {
        name = casts_without_array_value,
        rule = PreferCastsMethodRule,
        code = indoc! {r"
            <?php

            class User
            {
                protected $casts;
            }
        "}
    }

    test_lint_success! {
        name = static_casts_left_alone,
        rule = PreferCastsMethodRule,
        code = indoc! {r"
            <?php

            class Registry
            {
                protected static $casts = ['a' => 'b'];
            }
        "}
    }
