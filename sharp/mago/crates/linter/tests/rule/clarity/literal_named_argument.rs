use indoc::indoc;
use mago_linter::rule::LiteralNamedArgumentRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = first_argument_skipped_by_default,
        rule = LiteralNamedArgumentRule,
        code = indoc! {r"
            <?php

            config('app.name');
        "}
    }

    test_lint_failure! {
        name = second_argument_checked,
        rule = LiteralNamedArgumentRule,
        count = 1,
        code = indoc! {r"
            <?php

            data_set($array, 'key');
        "}
    }

    test_lint_failure! {
        name = first_argument_checked_when_enabled,
        rule = LiteralNamedArgumentRule,
        settings = |s: &mut Settings| s.rules.literal_named_argument.config.check_first_argument = true,
        code = indoc! {r"
            <?php

            config('app.name');
        "}
    }

    test_lint_success! {
        name = named_arguments_are_fine,
        rule = LiteralNamedArgumentRule,
        code = indoc! {r"
            <?php

            set_option(key: 'foo', value: true);
        "}
    }

    test_lint_success! {
        name = below_threshold_no_report,
        rule = LiteralNamedArgumentRule,
        settings = |s: &mut Settings| s.rules.literal_named_argument.config.threshold = 3,
        code = indoc! {r"
            <?php

            foo('a', 'b');
        "}
    }

    test_lint_failure! {
        name = at_threshold_reports,
        rule = LiteralNamedArgumentRule,
        count = 2,
        settings = |s: &mut Settings| {
            s.rules.literal_named_argument.config.threshold = 2;
            s.rules.literal_named_argument.config.check_first_argument = true;
        },
        code = indoc! {r"
            <?php

            foo('a', 'b');
        "}
    }

    test_lint_failure! {
        name = above_threshold_reports_all,
        rule = LiteralNamedArgumentRule,
        count = 3,
        settings = |s: &mut Settings| {
            s.rules.literal_named_argument.config.threshold = 2;
            s.rules.literal_named_argument.config.check_first_argument = true;
        },
        code = indoc! {r"
            <?php

            foo('a', 'b', 'c');
        "}
    }

    test_lint_success! {
        name = threshold_with_first_arg_skipped,
        rule = LiteralNamedArgumentRule,
        settings = |s: &mut Settings| {
            s.rules.literal_named_argument.config.threshold = 2;
            s.rules.literal_named_argument.config.check_first_argument = false;
        },
        code = indoc! {r"
            <?php

            foo('a', 'b');
        "}
    }
