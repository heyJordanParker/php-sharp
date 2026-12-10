use indoc::indoc;
use mago_linter::rule::ExcessiveParameterListRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = constructor_within_constructor_threshold,
        rule = ExcessiveParameterListRule,
        settings = |s: &mut Settings| {
            s.rules.excessive_parameter_list.config.threshold = 3;
            s.rules.excessive_parameter_list.config.constructor_threshold = Some(8);
        },
        code = indoc! {r"
            <?php

            class User {
                public function __construct($a, $b, $c, $d, $e, $f) {}
            }
        "}
    }

    test_lint_failure! {
        name = constructor_exceeds_constructor_threshold,
        rule = ExcessiveParameterListRule,
        settings = |s: &mut Settings| {
            s.rules.excessive_parameter_list.config.threshold = 3;
            s.rules.excessive_parameter_list.config.constructor_threshold = Some(4);
        },
        code = indoc! {r"
            <?php

            class User {
                public function __construct($a, $b, $c, $d, $e) {}
            }
        "}
    }

    test_lint_failure! {
        name = method_still_uses_regular_threshold,
        rule = ExcessiveParameterListRule,
        settings = |s: &mut Settings| {
            s.rules.excessive_parameter_list.config.threshold = 3;
            s.rules.excessive_parameter_list.config.constructor_threshold = Some(8);
        },
        code = indoc! {r"
            <?php

            class User {
                public function doSomething($a, $b, $c, $d) {}
            }
        "}
    }

    test_lint_success! {
        name = constructor_falls_back_to_threshold_when_unset,
        rule = ExcessiveParameterListRule,
        settings = |s: &mut Settings| {
            s.rules.excessive_parameter_list.config.threshold = 6;
        },
        code = indoc! {r"
            <?php

            class User {
                public function __construct($a, $b, $c, $d, $e, $f) {}
            }
        "}
    }

    test_lint_failure! {
        name = constructor_exceeds_fallback_threshold,
        rule = ExcessiveParameterListRule,
        settings = |s: &mut Settings| {
            s.rules.excessive_parameter_list.config.threshold = 3;
        },
        code = indoc! {r"
            <?php

            class User {
                public function __construct($a, $b, $c, $d) {}
            }
        "}
    }
