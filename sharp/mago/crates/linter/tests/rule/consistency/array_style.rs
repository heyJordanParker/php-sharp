use indoc::indoc;
use mago_linter::rule::ArrayStyleOption;
use mago_linter::rule::ArrayStyleRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = long_style_skips_destructuring_targets,
        rule = ArrayStyleRule,
        settings = |s: &mut Settings| {
            s.rules.array_style.config.style = ArrayStyleOption::Long;
        },
        code = indoc! {r"
            <?php

            [$a, $b] = $pair;
            [$c, [$d, $e]] = $nested;
            ['x' => $f, 'y' => $g] = $point;
            foreach ($pairs as [$h, $i]) {}
            foreach ($pairs as $key => [$j, $k]) {}
            list([$m, $n]) = $nested;
            foreach ($pairs as list([$o])) {}
            $l = array(1, 2);
        "}
    }

    test_lint_failure! {
        name = long_style_flags_arrays_next_to_destructuring,
        rule = ArrayStyleRule,
        count = 5,
        settings = |s: &mut Settings| {
            s.rules.array_style.config.style = ArrayStyleOption::Long;
        },
        code = indoc! {r"
            <?php

            $a = [1, 2];
            [$b, $c] = [3, 4];
            [$d] = [[5]];
            $e[[6][0]] = 7;
        "}
    }
