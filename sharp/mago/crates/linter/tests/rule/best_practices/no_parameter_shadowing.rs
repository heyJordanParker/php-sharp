use indoc::indoc;
use mago_linter::rule::NoParameterShadowingRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = no_shadowing,
        rule = NoParameterShadowingRule,
        code = indoc! {r"
            <?php

            function read(array $domains, array $locales): void
            {
                foreach ($domains as $domain) {
                    echo $domain;
                }
            }
        "}
    }

    test_lint_success! {
        name = no_params,
        rule = NoParameterShadowingRule,
        code = indoc! {r"
            <?php

            function noParams(): void
            {
                foreach ($items as $item) {
                    echo $item;
                }
            }
        "}
    }

    test_lint_success! {
        name = nested_closure_does_not_trigger,
        rule = NoParameterShadowingRule,
        code = indoc! {r"
            <?php

            function outer(string $name): void
            {
                $fn = function (string $name): void {
                    echo $name;
                };
            }
        "}
    }

    test_lint_failure! {
        name = foreach_value_shadows_param,
        rule = NoParameterShadowingRule,
        code = indoc! {r"
            <?php

            function read(array $domains, array $locales): void
            {
                $translations = getTranslations($domains, $locales);

                foreach ($translations as $namespace => $locales) {
                    echo $namespace;
                }
            }
        "}
    }

    test_lint_failure! {
        name = foreach_key_shadows_param,
        rule = NoParameterShadowingRule,
        code = indoc! {r"
            <?php

            function process(string $key, array $items): void
            {
                foreach ($items as $key => $value) {
                    echo $value;
                }
            }
        "}
    }

    test_lint_failure! {
        name = catch_shadows_param,
        rule = NoParameterShadowingRule,
        code = indoc! {r"
            <?php

            function handle(Exception $e): void
            {
                try {
                    doSomething();
                } catch (RuntimeException $e) {
                    log($e);
                }
            }
        "}
    }

    test_lint_failure! {
        name = multiple_shadows,
        rule = NoParameterShadowingRule,
        count = 2,
        code = indoc! {r"
            <?php

            function process(string $key, array $items): void
            {
                foreach ($items as $key => $items) {
                    echo $key;
                }
            }
        "}
    }

    test_lint_success! {
        name = method_with_abstract_body,
        rule = NoParameterShadowingRule,
        code = indoc! {r"
            <?php

            abstract class Foo
            {
                abstract public function bar(string $name): void;
            }
        "}
    }

    test_lint_failure! {
        name = closure_param_shadowed,
        rule = NoParameterShadowingRule,
        code = indoc! {r"
            <?php

            $fn = function (array $items): void {
                foreach ($items as $key => $items) {
                    echo $key;
                }
            };
        "}
    }

    test_lint_failure! {
        name = global_shadows_param,
        rule = NoParameterShadowingRule,
        code = indoc! {r"
            <?php

            function test(int &$out): void {
                global $out;

                $out = 42;
            }
        "}
    }

    test_lint_failure! {
        name = static_shadows_param,
        rule = NoParameterShadowingRule,
        code = indoc! {r"
            <?php

            function test(int $count): void {
                static $count = 0;

                $count++;
            }
        "}
    }

    test_lint_success! {
        name = global_unrelated_name,
        rule = NoParameterShadowingRule,
        code = indoc! {r"
            <?php

            function test(int $value): void {
                global $registry;

                $registry[$value] = true;
            }
        "}
    }
