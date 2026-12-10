use indoc::indoc;
use mago_linter::rule::DeprecatedCastRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = double_deprecated,
        rule = DeprecatedCastRule,
        code = indoc! {r"
            <?php

            (double) $value;
        "}
    }

    test_lint_failure! {
        name = integer_deprecated,
        rule = DeprecatedCastRule,
        code = indoc! {r"
            <?php

            (integer) $value;
        "}
    }

    test_lint_failure! {
        name = boolean_deprecated,
        rule = DeprecatedCastRule,
        code = indoc! {r"
            <?php

            (boolean) $value;
        "}
    }

    test_lint_failure! {
        name = binary_deprecated,
        rule = DeprecatedCastRule,
        code = indoc! {r"
            <?php

            (binary) $value;
        "}
    }

    test_lint_success! {
        name = int_cast_not_flagged,
        rule = DeprecatedCastRule,
        code = indoc! {r"
            <?php

            (int) $value;
        "}
    }

    test_lint_success! {
        name = bool_cast_not_flagged,
        rule = DeprecatedCastRule,
        code = indoc! {r"
            <?php

            (bool) $value;
        "}
    }

    test_lint_success! {
        name = float_cast_not_flagged,
        rule = DeprecatedCastRule,
        code = indoc! {r"
            <?php

            (float) $value;
        "}
    }

    test_lint_success! {
        name = string_cast_not_flagged,
        rule = DeprecatedCastRule,
        code = indoc! {r"
            <?php

            (string) $value;
        "}
    }
