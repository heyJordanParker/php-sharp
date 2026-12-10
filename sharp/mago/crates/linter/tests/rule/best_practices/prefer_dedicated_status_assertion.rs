use indoc::indoc;
use mago_linter::rule::PreferDedicatedStatusAssertionRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = assert_status_ok,
        rule = PreferDedicatedStatusAssertionRule,
        code = indoc! {r"
            <?php

            $response->assertStatus(200);
        "}
    }

    test_lint_failure! {
        name = assert_status_not_found,
        rule = PreferDedicatedStatusAssertionRule,
        code = indoc! {r"
            <?php

            $this->get('/missing')->assertStatus(404);
        "}
    }

    test_lint_success! {
        name = dedicated_method_used,
        rule = PreferDedicatedStatusAssertionRule,
        code = indoc! {r"
            <?php

            $response->assertOk();
        "}
    }

    test_lint_success! {
        name = unknown_status_code,
        rule = PreferDedicatedStatusAssertionRule,
        code = indoc! {r"
            <?php

            $response->assertStatus(599);
        "}
    }

    test_lint_success! {
        name = non_literal_status_code,
        rule = PreferDedicatedStatusAssertionRule,
        code = indoc! {r"
            <?php

            $response->assertStatus($code);
        "}
    }

    test_lint_fix! {
        name = fix_assert_status_to_not_found,
        rule = PreferDedicatedStatusAssertionRule,
        code = indoc! {r"
            <?php

            $response->assertStatus(404);
        "},
        fixed = indoc! {r"
            <?php

            $response->assertNotFound();
        "}
    }
