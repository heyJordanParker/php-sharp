use indoc::indoc;
use mago_linter::rule::NoRedundantBinaryStringPrefixRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = plain_single_quoted_string,
        rule = NoRedundantBinaryStringPrefixRule,
        code = indoc! {r#"
            <?php

            $foo = 'hello';
        "#}
    }

    test_lint_success! {
        name = plain_double_quoted_string,
        rule = NoRedundantBinaryStringPrefixRule,
        code = indoc! {r#"
            <?php

            $foo = "hello";
        "#}
    }

    test_lint_success! {
        name = plain_interpolated_string,
        rule = NoRedundantBinaryStringPrefixRule,
        code = indoc! {r#"
            <?php

            $foo = "hello $name";
        "#}
    }

    test_lint_success! {
        name = plain_heredoc,
        rule = NoRedundantBinaryStringPrefixRule,
        code = "<?php\n\n$foo = <<<EOT\nhello\nEOT;\n"
    }

    test_lint_success! {
        name = plain_nowdoc,
        rule = NoRedundantBinaryStringPrefixRule,
        code = "<?php\n\n$foo = <<<'EOT'\nhello\nEOT;\n"
    }

    test_lint_failure! {
        name = b_prefix_single_quoted,
        rule = NoRedundantBinaryStringPrefixRule,
        count = 1,
        code = indoc! {r#"
            <?php

            $foo = b'hello';
        "#}
    }

    test_lint_failure! {
        name = upper_b_prefix_single_quoted,
        rule = NoRedundantBinaryStringPrefixRule,
        count = 1,
        code = indoc! {r#"
            <?php

            $foo = B'hello';
        "#}
    }

    test_lint_failure! {
        name = b_prefix_double_quoted,
        rule = NoRedundantBinaryStringPrefixRule,
        count = 1,
        code = indoc! {r#"
            <?php

            $foo = b"hello";
        "#}
    }

    test_lint_failure! {
        name = b_prefix_interpolated,
        rule = NoRedundantBinaryStringPrefixRule,
        count = 1,
        code = indoc! {r#"
            <?php

            $foo = b"hello $name";
        "#}
    }

    test_lint_failure! {
        name = b_prefix_heredoc,
        rule = NoRedundantBinaryStringPrefixRule,
        count = 1,
        code = "<?php\n\n$foo = b<<<EOT\nhello\nEOT;\n"
    }

    test_lint_failure! {
        name = b_prefix_nowdoc,
        rule = NoRedundantBinaryStringPrefixRule,
        count = 1,
        code = "<?php\n\n$foo = b<<<'EOT'\nhello\nEOT;\n"
    }

    test_lint_failure! {
        name = multiple_b_prefixes,
        rule = NoRedundantBinaryStringPrefixRule,
        count = 3,
        code = indoc! {r#"
            <?php

            $a = b'hello';
            $b = B"world";
            $c = b"foo $bar";
        "#}
    }
