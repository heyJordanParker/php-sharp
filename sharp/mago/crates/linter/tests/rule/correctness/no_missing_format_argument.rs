use indoc::indoc;
use mago_linter::rule::NoMissingFormatArgumentRule;
use mago_linter::settings::Settings;

use crate::harness::collect_issues;
use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = sprintf_all_args_provided,
        rule = NoMissingFormatArgumentRule,
        code = indoc! {r"
            <?php

            $result = sprintf('Hello %s, you have %d messages', $name, $count);
        "},
    }

    test_lint_success! {
        name = sprintf_no_placeholders,
        rule = NoMissingFormatArgumentRule,
        code = indoc! {r"
            <?php

            $result = sprintf('Hello world');
        "},
    }

    test_lint_success! {
        name = sprintf_escaped_percent,
        rule = NoMissingFormatArgumentRule,
        code = indoc! {r"
            <?php

            $result = sprintf('100%% complete');
        "},
    }

    test_lint_success! {
        name = sprintf_positional_with_enough_args,
        rule = NoMissingFormatArgumentRule,
        code = indoc! {r"
            <?php

            $result = sprintf('Hello %2$s, you have %1$d messages', $count, $name);
        "},
    }

    test_lint_success! {
        name = sprintf_positional_reused,
        rule = NoMissingFormatArgumentRule,
        code = indoc! {r"
            <?php

            $result = sprintf('Hello %1$s, again %1$s', $name);
        "},
    }

    test_lint_success! {
        name = sprintf_non_literal_format,
        rule = NoMissingFormatArgumentRule,
        code = indoc! {r"
            <?php

            $result = sprintf($format, $value);
        "},
    }

    test_lint_success! {
        name = printf_enough_args,
        rule = NoMissingFormatArgumentRule,
        code = indoc! {r"
            <?php

            printf('Hello %s', $name);
        "},
    }

    test_lint_success! {
        name = vsprintf_has_array,
        rule = NoMissingFormatArgumentRule,
        code = indoc! {r"
            <?php

            $result = vsprintf('Hello %s', $values);
        "},
    }

    test_lint_failure! {
        name = sprintf_missing_argument,
        rule = NoMissingFormatArgumentRule,
        count = 1,
        code = indoc! {r"
            <?php

            $result = sprintf('Hello %s, you have %d messages', $name);
        "},
    }

    test_lint_failure! {
        name = printf_no_values,
        rule = NoMissingFormatArgumentRule,
        count = 1,
        code = indoc! {r"
            <?php

            printf('Hello %s');
        "},
    }

    test_lint_failure! {
        name = sprintf_positional_missing_higher,
        rule = NoMissingFormatArgumentRule,
        count = 1,
        code = indoc! {r"
            <?php

            $result = sprintf('Hello %2$s, you have %1$d messages', $count);
        "},
    }

    test_lint_success! {
        name = fprintf_enough_args,
        rule = NoMissingFormatArgumentRule,
        code = indoc! {r"
            <?php

            fprintf($handle, 'Hello %s', $name);
        "},
    }

    test_lint_failure! {
        name = fprintf_missing_format_arg,
        rule = NoMissingFormatArgumentRule,
        count = 1,
        code = indoc! {r"
            <?php

            fprintf($handle, 'Hello %s %s', $name);
        "},
    }

    test_lint_success! {
        name = sprintf_with_extra_args_is_ok,
        rule = NoMissingFormatArgumentRule,
        code = indoc! {r"
            <?php

            $result = sprintf('Hello %s', $name, $extra);
        "},
    }

    test_lint_failure! {
        name = vsprintf_missing_array,
        rule = NoMissingFormatArgumentRule,
        count = 1,
        code = indoc! {r"
            <?php

            $result = vsprintf('Hello %s');
        "},
    }

fn the_message_of(format: &str) -> Option<String> {
    let code = format!("<?php\n\nsprintf({format});\n");
    let issues = collect_issues::<NoMissingFormatArgumentRule, fn(&mut Settings)>(&code, None, None);

    issues.iter().next().map(|issue| issue.message.clone())
}

macro_rules! test_the_call_asks_for {
    ($name:ident, $format:expr, $message:expr) => {
        #[test]
        fn $name() {
            assert_eq!(the_message_of($format).as_deref(), $message);
        }
    };
}

test_the_call_asks_for!(an_empty_format_asks_for_no_value, "''", None);
test_the_call_asks_for!(a_format_without_placeholders_asks_for_no_value, "'Hello world'", None);
test_the_call_asks_for!(escaped_percents_ask_for_no_value, "'100%%%% complete%%'", None);
test_the_call_asks_for!(a_trailing_percent_asks_for_no_value, "'Hello %'", None);
test_the_call_asks_for!(adjacent_percents_ask_for_no_value, "'%%%%'", None);
test_the_call_asks_for!(
    a_trailing_percent_after_a_placeholder_leaves_the_placeholder,
    "'Hello %s %'",
    Some("Call to `sprintf` contains 1 placeholder, 1 value given.")
);
test_the_call_asks_for!(
    sequential_placeholders_ask_for_one_value_each,
    "'Hello %s, you have %d messages'",
    Some("Call to `sprintf` contains 2 placeholders, 2 values given.")
);
test_the_call_asks_for!(
    positional_placeholders_ask_for_the_highest_position,
    "'Hello %2$s, you have %1$d messages'",
    Some("Call to `sprintf` contains 2 placeholders, 2 values given.")
);
test_the_call_asks_for!(
    a_reused_position_asks_for_one_value,
    "'%1$s %1$s %1$s'",
    Some("Call to `sprintf` contains 3 placeholders, 1 value given.")
);
test_the_call_asks_for!(
    positions_out_of_order_ask_for_the_highest,
    "'%5$d %1$s'",
    Some("Call to `sprintf` contains 2 placeholders, 5 values given.")
);
test_the_call_asks_for!(
    positions_in_order_ask_for_the_highest,
    "'%1$s %5$d'",
    Some("Call to `sprintf` contains 2 placeholders, 5 values given.")
);
test_the_call_asks_for!(
    every_specifier_asks_for_a_value,
    "'%s %d %u %f %F %e %E %x %X %o %b %c'",
    Some("Call to `sprintf` contains 12 placeholders, 12 values given.")
);
test_the_call_asks_for!(
    flags_and_width_ask_for_one_value_each,
    "\"%-10s %+d %0d %'x5s\"",
    Some("Call to `sprintf` contains 4 placeholders, 4 values given.")
);
test_the_call_asks_for!(
    precision_asks_for_one_value_each,
    "'%.2f %5.2f %.0d'",
    Some("Call to `sprintf` contains 3 placeholders, 3 values given.")
);
test_the_call_asks_for!(
    positions_with_width_and_precision_ask_for_the_highest,
    "'%1$10s %2$05d %1$.2f'",
    Some("Call to `sprintf` contains 3 placeholders, 2 values given.")
);
test_the_call_asks_for!(
    a_padding_character_asks_for_one_value_each,
    "\"%'*10s %' 05d\"",
    Some("Call to `sprintf` contains 2 placeholders, 2 values given.")
);
test_the_call_asks_for!(
    the_minus_flag_asks_for_one_value_each,
    "'%-s %-10d'",
    Some("Call to `sprintf` contains 2 placeholders, 2 values given.")
);
test_the_call_asks_for!(
    the_plus_flag_asks_for_one_value_each,
    "'%+d %+f'",
    Some("Call to `sprintf` contains 2 placeholders, 2 values given.")
);
test_the_call_asks_for!(
    the_space_flag_asks_for_one_value_each,
    "'% d % f'",
    Some("Call to `sprintf` contains 2 placeholders, 2 values given.")
);
