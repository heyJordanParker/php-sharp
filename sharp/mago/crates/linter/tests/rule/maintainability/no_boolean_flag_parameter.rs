use indoc::indoc;
use mago_linter::rule::NoBooleanFlagParameterRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = flag_in_if_condition,
        rule = NoBooleanFlagParameterRule,
        count = 1,
        code = indoc! {r"
            <?php

            function f(bool $verbose): void {
                if ($verbose) {
                    echo 'x';
                }
            }
        "}
    }

    test_lint_failure! {
        name = flag_negated_in_if_condition,
        rule = NoBooleanFlagParameterRule,
        count = 1,
        code = indoc! {r"
            <?php

            function f(bool $flag): void {
                if (!$flag) {
                    return;
                }
            }
        "}
    }

    test_lint_failure! {
        name = flag_in_elseif_condition,
        rule = NoBooleanFlagParameterRule,
        count = 1,
        code = indoc! {r"
            <?php

            function f(int $n, bool $flag): void {
                if ($n > 0) {
                    echo 'a';
                } elseif ($flag) {
                    echo 'b';
                }
            }
        "}
    }

    test_lint_failure! {
        name = flag_in_nested_if_condition,
        rule = NoBooleanFlagParameterRule,
        count = 1,
        code = indoc! {r"
            <?php

            function f(int $n, bool $flag): void {
                if ($n > 0) {
                    if ($flag) {
                        echo 'x';
                    }
                }
            }
        "}
    }

    test_lint_failure! {
        name = flag_in_ternary,
        rule = NoBooleanFlagParameterRule,
        count = 1,
        code = indoc! {r"
            <?php

            function f(bool $flag): string {
                return $flag ? 'a' : 'b';
            }
        "}
    }

    test_lint_failure! {
        name = flag_in_ternary_within_assignment,
        rule = NoBooleanFlagParameterRule,
        count = 1,
        code = indoc! {r"
            <?php

            function f(bool $flag): string {
                $result = $flag ? 'a' : 'b';

                return $result;
            }
        "}
    }

    // Reproduction of https://github.com/carthage-software/mago/issues/1988:
    // a boolean parameter that is only stored should not be flagged.
    test_lint_success! {
        name = stored_to_property,
        rule = NoBooleanFlagParameterRule,
        code = indoc! {r"
            <?php

            class A {
                private bool $myBool;

                public function update(bool $myBool): void {
                    $this->myBool = $myBool;
                }
            }
        "}
    }

    test_lint_success! {
        name = stored_to_local,
        rule = NoBooleanFlagParameterRule,
        code = indoc! {r"
            <?php

            function f(bool $flag): void {
                $copy = $flag;
            }
        "}
    }

    // A boolean combined into a stored value (not branched on) is not a flag —
    // mirrors `$this->enableFoo = $this->enableAll || $enableFoo`.
    test_lint_success! {
        name = combined_into_stored_value,
        rule = NoBooleanFlagParameterRule,
        code = indoc! {r"
            <?php

            class A {
                private bool $enableFoo = false;
                private bool $enableAll = false;

                public function configure(bool $enableFoo): void {
                    $this->enableFoo = $this->enableAll || $enableFoo;
                }
            }
        "}
    }

    test_lint_success! {
        name = passed_to_call,
        rule = NoBooleanFlagParameterRule,
        code = indoc! {r"
            <?php

            function f(bool $flag): void {
                g($flag);
            }
        "}
    }

    test_lint_success! {
        name = returned_directly,
        rule = NoBooleanFlagParameterRule,
        code = indoc! {r"
            <?php

            function f(bool $flag): bool {
                return $flag;
            }
        "}
    }

    test_lint_success! {
        name = unused_parameter,
        rule = NoBooleanFlagParameterRule,
        code = indoc! {r"
            <?php

            function f(bool $flag): void {
                do_thing();
            }
        "}
    }
