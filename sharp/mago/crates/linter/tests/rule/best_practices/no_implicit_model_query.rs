use indoc::indoc;
use mago_linter::rule::NoImplicitModelQueryRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = static_where_on_model,
        rule = NoImplicitModelQueryRule,
        code = indoc! {r"
            <?php

            $users = User::where('is_active', true)->get();
        "}
    }

    test_lint_failure! {
        name = static_with_on_model,
        rule = NoImplicitModelQueryRule,
        count = 1,
        code = indoc! {r"
            <?php

            $posts = Post::with('author')->latest()->get();
        "}
    }

    test_lint_success! {
        name = explicit_query,
        rule = NoImplicitModelQueryRule,
        code = indoc! {r"
            <?php

            $users = User::query()->where('is_active', true)->get();
        "}
    }

    test_lint_success! {
        name = finder_methods_allowed,
        rule = NoImplicitModelQueryRule,
        code = indoc! {r"
            <?php

            $user = User::find(1);
            $first = User::create(['name' => 'Jane']);
        "}
    }

    test_lint_success! {
        name = support_helper_not_flagged,
        rule = NoImplicitModelQueryRule,
        code = indoc! {r"
            <?php

            $filtered = Arr::where($items, fn ($value) => $value !== null);
        "}
    }

    test_lint_fix! {
        name = fix_inserts_query,
        rule = NoImplicitModelQueryRule,
        code = indoc! {r"
            <?php

            $users = User::where('is_active', true)->get();
        "},
        fixed = indoc! {r"
            <?php

            $users = User::query()->where('is_active', true)->get();
        "}
    }
