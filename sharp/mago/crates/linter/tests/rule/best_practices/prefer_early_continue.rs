use indoc::indoc;
use mago_linter::rule::PreferEarlyContinueRule;

use crate::harness::test_lint_fix;

    test_lint_fix! {
        name = fix_without_comments_keeps_compact_shape,
        rule = PreferEarlyContinueRule,
        code = indoc! {r"
            <?php

            foreach ($nodes as $node) {
                if (is_array($node)) {
                    process($node);
                }
            }
        "},
        fixed = indoc! {r"
            <?php

            foreach ($nodes as $node) {
                if (!(is_array($node))) { continue; }

            process($node);
            }
        "}
    }

    // Regression for issue #1946: comments inside the if body must survive
    // the rewrite. The result may be poorly indented; `--fmt` handles that.
    test_lint_fix! {
        name = fix_preserves_leading_comment,
        rule = PreferEarlyContinueRule,
        code = indoc! {r"
            <?php

            foreach ($nodes as $node) {
                if (is_array($node)) {
                    // keep only array nodes
                    process($node);
                }
            }
        "},
        fixed = indoc! {r"
            <?php

            foreach ($nodes as $node) {
                if (!(is_array($node))) { continue; }

                    // keep only array nodes
                    process($node);
            }
        "}
    }

    test_lint_fix! {
        name = fix_preserves_trailing_comment,
        rule = PreferEarlyContinueRule,
        code = indoc! {r"
            <?php

            foreach ($nodes as $node) {
                if (is_array($node)) {
                    process($node);
                    // trailing note
                }
            }
        "},
        fixed = concat!(
            "<?php\n",
            "\n",
            "foreach ($nodes as $node) {\n",
            "    if (!(is_array($node))) { continue; }\n",
            "\n",
            "process($node);\n",
            "        // trailing note\n",
            "    \n",
            "}\n",
        )
    }

    test_lint_fix! {
        name = fix_preserves_comments_in_colon_delimited_body,
        rule = PreferEarlyContinueRule,
        code = indoc! {r"
            <?php

            foreach ($nodes as $node):
                if (is_array($node)):
                    // leading note
                    process($node);
                    // trailing note
                endif;
            endforeach;
        "},
        fixed = concat!(
            "<?php\n",
            "\n",
            "foreach ($nodes as $node):\n",
            "    if (!(is_array($node))){ continue; }\n",
            "\n",
            "        // leading note\n",
            "        process($node);\n",
            "        // trailing note\n",
            "    \n",
            "endforeach;\n",
        )
    }

    test_lint_fix! {
        name = fix_preserves_comment_before_non_block_statement,
        rule = PreferEarlyContinueRule,
        code = indoc! {r"
            <?php

            foreach ($nodes as $node) {
                if (is_array($node)) /* keep */ process($node);
            }
        "},
        fixed = indoc! {r"
            <?php

            foreach ($nodes as $node) {
                if (!(is_array($node))) { continue; }
             /* keep */ process($node);
            }
        "}
    }
