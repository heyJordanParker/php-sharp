use indoc::indoc;
use mago_linter::rule::AmbiguousFunctionCallRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = language_constructs_are_not_ambiguous_function_calls,
        rule = AmbiguousFunctionCallRule,
        code = indoc! {r#"
            <?php

            namespace App;

            final readonly class Value
            {
                public function __construct(public string $value) {}

                public function withValue(string $value): self
                {
                    return clone($this, ['value' => $value]);
                }
            }

            $exit = exit('done');
            $die = die('done');
        "#}
    }

    test_lint_success! {
        name = language_construct_names_are_case_insensitive,
        rule = AmbiguousFunctionCallRule,
        code = indoc! {r#"
            <?php

            namespace App;

            function copy(object $value): object
            {
                return ClOnE($value);
            }

            $exit = EXIT('done');
            $die = DiE('done');
        "#}
    }

    test_lint_failure! {
        name = similarly_named_functions_remain_ambiguous,
        rule = AmbiguousFunctionCallRule,
        count = 3,
        code = indoc! {r#"
            <?php

            namespace App;

            clone_object($value);
            exit_now();
            die_hard();
        "#}
    }
