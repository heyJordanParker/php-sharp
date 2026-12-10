use indoc::indoc;
use mago_linter::rule::NoRedundantLiteralReturnRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = valid_different_return_values,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === null) {
                    return 'default';
                }
                return $x;
            }
        "}
    }

    test_lint_success! {
        name = valid_else_returns_different_value,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === null) {
                    return null;
                } else {
                    return 'something else';
                }
            }
        "}
    }

    test_lint_success! {
        name = valid_elseif_different_var,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x, $y) {
                if ($x === null) {
                    return null;
                } elseif ($y === '') {
                    return '';
                }
                return $x;
            }
        "}
    }

    test_lint_success! {
        name = valid_loose_equality,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x == null) {
                    return null;
                }
                return $x;
            }
        "}
    }

    test_lint_success! {
        name = valid_extra_statement_in_body,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === null) {
                    log('returning null');
                    return null;
                }
                return $x;
            }
        "}
    }

    test_lint_success! {
        name = valid_different_variables,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x, $y) {
                if ($x === null) {
                    return null;
                }
                return $y;
            }
        "}
    }

    test_lint_success! {
        name = valid_no_return_after_if,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === null) {
                    return null;
                }
                echo $x;
            }
        "}
    }

    test_lint_success! {
        name = valid_elseif_returns_different_literal,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === null) {
                    return null;
                } elseif ($x === '') {
                    return 'empty';
                }
                return $x;
            }
        "}
    }

    test_lint_failure! {
        name = null_check,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === null) {
                    return null;
                }
                return $x;
            }
        "}
    }

    test_lint_failure! {
        name = null_check_reversed,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if (null === $x) {
                    return null;
                }
                return $x;
            }
        "}
    }

    test_lint_failure! {
        name = true_check,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === true) {
                    return true;
                }
                return $x;
            }
        "}
    }

    test_lint_failure! {
        name = false_check,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === false) {
                    return false;
                }
                return $x;
            }
        "}
    }

    test_lint_failure! {
        name = integer_check,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === 0) {
                    return 0;
                }
                return $x;
            }
        "}
    }

    test_lint_failure! {
        name = string_check,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === 'default') {
                    return 'default';
                }
                return $x;
            }
        "}
    }

    test_lint_failure! {
        name = empty_array_check,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === []) {
                    return [];
                }
                return $x;
            }
        "}
    }

    test_lint_failure! {
        name = empty_legacy_array_check,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === array()) {
                    return array();
                }
                return $x;
            }
        "}
    }

    test_lint_failure! {
        name = non_empty_array_check,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === [1, 2, 3]) {
                    return [1, 2, 3];
                }
                return $x;
            }
        "}
    }

    test_lint_failure! {
        name = with_else_clause,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === null) {
                    return null;
                } else {
                    return $x;
                }
            }
        "}
    }

    test_lint_failure! {
        name = with_elseif_and_return,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === null) {
                    return null;
                } elseif ($x === '') {
                    return '';
                }
                return $x;
            }
        "}
    }

    test_lint_failure! {
        name = with_elseif_and_else,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === null) {
                    return null;
                } elseif ($x === '') {
                    return '';
                } else {
                    return $x;
                }
            }
        "}
    }

    test_lint_failure! {
        name = multiple_elseif_clauses,
        rule = NoRedundantLiteralReturnRule,
        code = indoc! {r"
            <?php

            function getValue($x) {
                if ($x === null) {
                    return null;
                } elseif ($x === '') {
                    return '';
                } elseif ($x === 0) {
                    return 0;
                }
                return $x;
            }
        "}
    }
