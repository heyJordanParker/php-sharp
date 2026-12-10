use indoc::indoc;
use mago_linter::rule::NoNullPropertyInitRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = nullable_without_init_is_ok,
        rule = NoNullPropertyInitRule,
        code = indoc! {r"
            <?php

            class Foo {
                private ?string $name;
            }
        "}
    }

    test_lint_success! {
        name = nullable_with_non_null_init_is_ok,
        rule = NoNullPropertyInitRule,
        code = indoc! {r#"
            <?php

            class Foo {
                private ?string $name = "default";
            }
        "#}
    }

    test_lint_success! {
        name = non_nullable_with_null_is_ok,
        rule = NoNullPropertyInitRule,
        code = indoc! {r"
            <?php

            class Foo {
                private string $name = '';
            }
        "}
    }

    test_lint_failure! {
        name = untyped_nullable_name_with_null_init_is_bad,
        rule = NoNullPropertyInitRule,
        code = indoc! {r"
            <?php

            class Foo {
                public $name = null;
            }
        "}
    }

    test_lint_success! {
        name = nullable_typed_property_with_null_init_is_ok,
        rule = NoNullPropertyInitRule,
        code = indoc! {r"
            <?php

            class Foo {
                private ?string $name = null;
            }
        "}
    }

    test_lint_success! {
        name = union_typed_property_with_null_init_is_ok,
        rule = NoNullPropertyInitRule,
        code = indoc! {r"
            <?php

            class Foo {
                private string|null $name = null;
            }
        "}
    }

    test_lint_failure! {
        name = untyped_with_null_init_is_bad,
        rule = NoNullPropertyInitRule,
        code = indoc! {r"
            <?php

            class Foo {
                public $bar = null;
            }
        "}
    }

    test_lint_failure! {
        name = var_with_null_init_is_bad,
        rule = NoNullPropertyInitRule,
        code = indoc! {r"
            <?php

            class Foo {
                var $bar = null;
            }
        "}
    }

    test_lint_failure! {
        name = static_untyped_with_null_init_is_bad,
        rule = NoNullPropertyInitRule,
        code = indoc! {r"
            <?php

            class Foo {
                public static $bar = null;
            }
        "}
    }

    test_lint_success! {
        name = non_null_typed_property_not_flagged,
        rule = NoNullPropertyInitRule,
        code = indoc! {r"
            <?php

            class Foo {
                private string $name;
            }
        "}
    }
