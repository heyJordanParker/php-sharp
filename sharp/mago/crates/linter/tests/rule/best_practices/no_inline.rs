use indoc::indoc;
use mago_linter::rule::NoInlineRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = code_only_not_flagged,
        rule = NoInlineRule,
        code = indoc! {r#"
            <?php

            namespace App;

            function add(int $a, int $b): int
            {
                return $a + $b;
            }
        "#}
    }

    test_lint_success! {
        name = inline_content_within_php_tags_not_flagged,
        rule = NoInlineRule,
        code = indoc! {r#"
            <?php

            namespace App;

            echo "Hello, world!";
        "#}
    }

    test_lint_success! {
        name = empty_file_not_flagged,
        rule = NoInlineRule,
        code = ""
    }

    test_lint_success! {
        name = no_code_not_flagged,
        rule = NoInlineRule,
        code = "<?php"
    }

    test_lint_failure! {
        name = inline_content_before_php_tag_flagged,
        rule = NoInlineRule,
        code = indoc! {r#"
            Hello, world!

            <?php

            echo "Hello, world!";
        "#}
    }

    test_lint_failure! {
        name = inline_content_after_php_tag_flagged,
        rule = NoInlineRule,
        code = indoc! {r#"
            <?php

            echo "Hello, world!";

            ?>

            Goodbye, world!
        "#}
    }

    test_lint_failure! {
        name = inline_content_between_php_tags_flagged,
        rule = NoInlineRule,
        code = indoc! {r#"
            <?php

            echo "Hello, world!";

            ?>

            This should not be here.

            <?php

            echo "Goodbye, world!";
        "#}
    }

    test_lint_failure! {
        name = multiple_inline_contents_flagged,
        rule = NoInlineRule,
        count = 3,
        code = indoc! {r#"
            Hello, world!

            <?php

            echo "Hello, world!";

            ?>

            This should not be here.

            <?php

            echo "Goodbye, world!";

            ?>

            Goodbye, world!
        "#}
    }

    test_lint_failure! {
        name = whitespace_inline_content_flagged,
        rule = NoInlineRule,
        code = indoc! {r#"
            <?php

            echo "Hello, world!";

            ?> <?php
        "#}
    }

    test_lint_failure! {
        name = newline_inline_content_flagged,
        rule = NoInlineRule,
        code = indoc! {r#"
            <?php

            echo "Hello, world!";

            ?>

        "#}
    }
