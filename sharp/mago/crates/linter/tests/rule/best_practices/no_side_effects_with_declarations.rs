use indoc::indoc;
use mago_linter::rule::NoSideEffectsWithDeclarationsRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    fn enable(s: &mut Settings) {
        s.rules.no_side_effects_with_declarations.enabled = true;
    }

    fn strict(s: &mut Settings) {
        s.rules.no_side_effects_with_declarations.enabled = true;
        s.rules.no_side_effects_with_declarations.config.allow_conditional_declarations = false;
        s.rules.no_side_effects_with_declarations.config.allow_class_alias = false;
        s.rules.no_side_effects_with_declarations.config.allow_class_exists = false;
    }

    test_lint_success! {
        name = declarations_only,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            namespace App;

            class Foo {}

            function bar(): void {}

            const BAZ = 1;
        "#}
    }

    test_lint_success! {
        name = side_effects_only,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            echo 'hello';
            require_once 'bootstrap.php';
        "#}
    }

    test_lint_success! {
        name = empty_file,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php
        "#}
    }

    test_lint_success! {
        name = conditional_declaration_allowed_by_default,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            if (!class_exists('Foo')) {
                class Foo {}
            }

            class Bar {}
        "#}
    }

    test_lint_success! {
        name = conditional_if_else_both_declarations,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            if (defined('USE_X')) {
                class Foo implements X {}
            } else {
                class Foo implements Y {}
            }

            class Bar {}
        "#}
    }

    test_lint_failure! {
        name = conditional_if_else_with_side_effect_in_else,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            if (defined('USE_X')) {
                class Foo {}
            } else {
                echo 'fallback';
            }

            class Bar {}
        "#}
    }

    test_lint_failure! {
        name = conditional_if_with_side_effect_in_body,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            if (defined('USE_X')) {
                echo 'loading';
            }

            class Foo {}
        "#}
    }

    test_lint_success! {
        name = class_alias_allowed_by_default,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            class Foo {}

            class_alias('Foo', 'Bar');
        "#}
    }

    test_lint_success! {
        name = class_exists_allowed_by_default,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            class Foo {}

            class_exists('Foo');
        "#}
    }

    test_lint_success! {
        name = use_and_declare_are_neutral,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            declare(strict_types=1);

            namespace App;

            use Some\Other\Klass;

            class Foo {}
        "#}
    }

    test_lint_success! {
        name = braced_namespace_declarations_only,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            namespace App {
                class Foo {}
                function bar(): void {}
            }
        "#}
    }

    test_lint_failure! {
        name = echo_before_class,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            echo 'Loading...';

            class Foo {}
        "#}
    }

    test_lint_failure! {
        name = echo_inside_namespace,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            namespace App;

            echo 'hello';

            class Foo {}
        "#}
    }

    test_lint_failure! {
        name = require_with_declarations,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            require_once 'autoload.php';

            class Foo {}
        "#}
    }

    test_lint_failure! {
        name = arbitrary_function_call_with_declaration,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            some_setup_function();

            class Foo {}
        "#}
    }

    test_lint_failure! {
        name = braced_namespace_with_side_effects,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            namespace App {
                echo 'hello';
                class Foo {}
            }
        "#}
    }

    test_lint_failure! {
        name = conditional_declaration_disallowed_in_strict,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = strict,
        code = indoc! {r#"
            <?php

            if (!class_exists('Foo')) {
                class Foo {}
            }

            class Bar {}
        "#}
    }

    test_lint_failure! {
        name = class_alias_disallowed_in_strict,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = strict,
        code = indoc! {r#"
            <?php

            class Foo {}

            class_alias('Foo', 'Bar');
        "#}
    }

    test_lint_failure! {
        name = class_exists_disallowed_in_strict,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = strict,
        code = indoc! {r#"
            <?php

            class Foo {}

            class_exists('Foo');
        "#}
    }

    test_lint_success! {
        name = echo_inside_function_body_is_not_a_top_level_side_effect,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            class Foo {
                public function bar(): void {
                    echo 'inside method, not a top-level side-effect';
                }
            }
        "#}
    }

    test_lint_success! {
        name = function_body_side_effects_are_fine,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            function setup(): void {
                require_once 'bootstrap.php';
                echo 'done';
            }

            class Foo {}
        "#}
    }

    test_lint_success! {
        name = namespaced_class_alias_allowed,
        rule = NoSideEffectsWithDeclarationsRule,
        settings = enable,
        code = indoc! {r#"
            <?php

            namespace App;

            class Foo {}

            \class_alias('App\Foo', 'App\Bar');
        "#}
    }
