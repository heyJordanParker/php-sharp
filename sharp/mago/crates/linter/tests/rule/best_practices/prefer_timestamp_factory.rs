use indoc::indoc;
use mago_linter::rule::PreferTimestampFactoryRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = timestamp_string_constructor,
        rule = PreferTimestampFactoryRule,
        code = indoc! {r"
            <?php

            $timestamp = time();
            $date = new DateTimeImmutable('@' . $timestamp);
        "}
    }

    test_lint_failure! {
        name = fully_qualified_timestamp_string_constructor,
        rule = PreferTimestampFactoryRule,
        code = indoc! {r"
            <?php

            $date = new \DateTimeImmutable('@' . time());
        "}
    }

    test_lint_failure! {
        name = aliased_timestamp_string_constructor,
        rule = PreferTimestampFactoryRule,
        code = indoc! {r"
            <?php

            namespace App;

            use DateTimeImmutable as ImmutableDateTime;

            $date = new ImmutableDateTime('@' . $timestamp);
        "}
    }

    test_lint_success! {
        name = other_datetime_constructors_are_not_reported,
        rule = PreferTimestampFactoryRule,
        code = indoc! {r"
            <?php

            $timestamp = time();

            $already_direct = DateTimeImmutable::createFromTimestamp($timestamp);
            $non_timestamp = new DateTimeImmutable($timestamp);
            $with_timezone = new DateTimeImmutable('@' . $timestamp, new DateTimeZone('UTC'));
            $mutable = new DateTime('@' . $timestamp);
            $not_a_timestamp = new DateTimeImmutable('timestamp: ' . $timestamp);
        "}
    }

    test_lint_success! {
        name = namespaced_class_with_the_same_short_name_is_not_reported,
        rule = PreferTimestampFactoryRule,
        code = indoc! {r"
            <?php

            namespace App;

            class DateTimeImmutable {}

            $date = new DateTimeImmutable('@' . $timestamp);
        "}
    }
