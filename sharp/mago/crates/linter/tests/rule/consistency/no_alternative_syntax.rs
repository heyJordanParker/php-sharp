use indoc::indoc;
use mago_linter::rule::NoAlternativeSyntaxRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = brace_if_is_ok,
        rule = NoAlternativeSyntaxRule,
        code = indoc! {r"
            <?php

            if ($a) {
                echo 'yes';
            }
        "}
    }

    test_lint_failure! {
        name = alternative_if_is_bad,
        rule = NoAlternativeSyntaxRule,
        code = indoc! {r"
            <?php

            if ($a):
                echo 'yes';
            endif;
        "}
    }

    test_lint_failure! {
        name = alternative_while_is_bad,
        rule = NoAlternativeSyntaxRule,
        code = indoc! {r"
            <?php

            while ($a):
                echo 'yes';
            endwhile;
        "}
    }

    test_lint_failure! {
        name = alternative_foreach_is_bad,
        rule = NoAlternativeSyntaxRule,
        code = indoc! {r"
            <?php

            foreach ($items as $item):
                echo $item;
            endforeach;
        "}
    }

    test_lint_failure! {
        name = alternative_for_is_bad,
        rule = NoAlternativeSyntaxRule,
        code = indoc! {r"
            <?php

            for ($i = 0; $i < 10; $i++):
                echo $i;
            endfor;
        "}
    }

    test_lint_failure! {
        name = alternative_switch_is_bad,
        rule = NoAlternativeSyntaxRule,
        code = indoc! {r"
            <?php

            switch ($value):
                case 1:
                    echo 'one';
                    break;
            endswitch;
        "}
    }

    test_lint_failure! {
        name = alternative_declare_is_bad,
        rule = NoAlternativeSyntaxRule,
        code = indoc! {r"
            <?php

            declare(ticks=1):
                echo 'hello';
            enddeclare;
        "}
    }
