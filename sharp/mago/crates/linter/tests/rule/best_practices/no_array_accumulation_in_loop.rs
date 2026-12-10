use indoc::indoc;
use mago_linter::rule::NoArrayAccumulationInLoopRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;
    test_lint_success! {
        name = array_merge_outside_loop,
        rule = NoArrayAccumulationInLoopRule,
        code = indoc! {r"
            <?php

            $chunks = [];
            foreach ($items as $item) {
                $chunks[] = $item;
            }
            $result = array_merge(...$chunks);
        "}
    }

    test_lint_success! {
        name = simple_push_in_loop,
        rule = NoArrayAccumulationInLoopRule,
        code = indoc! {r"
            <?php

            $result = [];
            foreach ($items as $item) {
                $result[] = $item;
            }
        "}
    }

    test_lint_failure! {
        name = array_merge_in_foreach,
        rule = NoArrayAccumulationInLoopRule,
        code = indoc! {r"
            <?php

            $result = [];
            foreach ($items as $item) {
                $result = array_merge($result, $item);
            }
        "}
    }

    test_lint_failure! {
        name = array_merge_recursive_in_foreach,
        rule = NoArrayAccumulationInLoopRule,
        code = indoc! {r"
            <?php

            $result = [];
            foreach ($items as $item) {
                $result = array_merge_recursive($result, $item);
            }
        "}
    }

    test_lint_failure! {
        name = array_merge_in_for,
        rule = NoArrayAccumulationInLoopRule,
        code = indoc! {r"
            <?php

            $result = [];
            for ($i = 0; $i < 100; $i++) {
                $result = array_merge($result, getItems($i));
            }
        "}
    }

    test_lint_failure! {
        name = array_merge_in_while,
        rule = NoArrayAccumulationInLoopRule,
        code = indoc! {r"
            <?php

            $result = [];
            while ($item = getNext()) {
                $result = array_merge($result, $item);
            }
        "}
    }

    test_lint_failure! {
        name = array_unique_in_loop,
        rule = NoArrayAccumulationInLoopRule,
        code = indoc! {r"
            <?php

            $result = [];
            foreach ($items as $item) {
                $result[] = $item;
                $result = array_unique($result);
            }
        "}
    }

    test_lint_failure! {
        name = array_values_in_loop,
        rule = NoArrayAccumulationInLoopRule,
        code = indoc! {r"
            <?php

            $result = [];
            foreach ($items as $item) {
                $result[] = $item;
                $result = array_values($result);
            }
        "}
    }

    test_lint_failure! {
        name = spread_in_foreach,
        rule = NoArrayAccumulationInLoopRule,
        code = indoc! {r"
            <?php

            $result = [];
            foreach ($items as $item) {
                $result = [...$result, ...$item];
            }
        "}
    }

    test_lint_failure! {
        name = array_merge_uppercase,
        rule = NoArrayAccumulationInLoopRule,
        code = indoc! {r"
            <?php

            $result = [];
            foreach ($items as $item) {
                $result = ARRAY_MERGE($result, $item);
            }
        "}
    }

    test_lint_failure! {
        name = nested_loop_only_inner_reported,
        rule = NoArrayAccumulationInLoopRule,
        count = 1,
        code = indoc! {r"
            <?php

            foreach ($groups as $group) {
                foreach ($group as $item) {
                    $result = array_merge($result, $item);
                }
            }
        "}
    }
