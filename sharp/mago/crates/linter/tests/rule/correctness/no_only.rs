use indoc::indoc;
use mago_linter::rule::NoOnlyRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = test_without_only,
        rule = NoOnlyRule,
        code = indoc! {r#"
            <?php

            test('example', function () {
                expect(true)->toBeTrue();
            });

            it('does something', function () {
                expect(1)->toBe(1);
            });
        "#}
    }

    test_lint_failure! {
        name = test_with_only,
        rule = NoOnlyRule,
        count = 1,
        code = indoc! {r#"
            <?php

            test('example', function () {
                expect(true)->toBeTrue();
            })->only();
        "#}
    }

    test_lint_failure! {
        name = it_with_only,
        rule = NoOnlyRule,
        count = 1,
        code = indoc! {r#"
            <?php

            it('does something', function () {
                expect(1)->toBe(1);
            })->only();
        "#}
    }

    test_lint_failure! {
        name = describe_with_only,
        rule = NoOnlyRule,
        count = 1,
        code = indoc! {r#"
            <?php

            describe('group', function () {
                test('test', function () {});
            })->only();
        "#}
    }

    test_lint_failure! {
        name = multiple_only,
        rule = NoOnlyRule,
        count = 2,
        code = indoc! {r#"
            <?php

            test('first', function () {})->only();
            it('second', function () {})->only();
        "#}
    }
