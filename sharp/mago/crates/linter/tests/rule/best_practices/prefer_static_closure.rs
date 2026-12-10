use indoc::indoc;
use mago_linter::rule::PreferStaticClosureRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    // Success cases - code should NOT produce lint issues

    test_lint_success! {
        name = closure_uses_this_directly,
        rule = PreferStaticClosureRule,
        code = indoc! {r"
            <?php

            class Foo {
                private int $value = 42;

                public function bar() {
                    $fn = function() {
                        return $this->value;
                    };
                }
            }
        "}
    }

    test_lint_success! {
        name = arrow_function_uses_this_directly,
        rule = PreferStaticClosureRule,
        code = indoc! {r"
            <?php

            class Foo {
                private int $value = 42;

                public function bar() {
                    $fn = fn() => $this->value;
                }
            }
        "}
    }

    test_lint_success! {
        name = nested_arrow_function_uses_this,
        rule = PreferStaticClosureRule,
        code = indoc! {r"
            <?php

            class Foo {
                private int $value = 42;

                public function bar() {
                    $fn = fn() => fn() => $this->value;
                }
            }
        "}
    }

    test_lint_success! {
        name = nested_closure_uses_this,
        rule = PreferStaticClosureRule,
        code = indoc! {r"
            <?php

            class Foo {
                private int $value = 42;

                public function bar() {
                    $fn = function() {
                        return function() {
                            return $this->value;
                        };
                    };
                }
            }
        "}
    }

    test_lint_success! {
        name = mixed_nested_closures_use_this,
        rule = PreferStaticClosureRule,
        code = indoc! {r"
            <?php

            class Foo {
                private int $value = 42;

                public function bar() {
                    // Arrow function containing closure that uses $this
                    $fn1 = fn() => function() {
                        return $this->value;
                    };

                    // Closure containing arrow function that uses $this
                    $fn2 = function() {
                        return fn() => $this->value;
                    };
                }
            }
        "}
    }

    test_lint_success! {
        name = deeply_nested_closures_use_this,
        rule = PreferStaticClosureRule,
        code = indoc! {r"
            <?php

            class Foo {
                private int $value = 42;

                public function bar() {
                    $fn = fn() => fn() => fn() => $this->value;
                }
            }
        "}
    }

    test_lint_success! {
        name = already_static_closure,
        rule = PreferStaticClosureRule,
        code = indoc! {r"
            <?php

            class Foo {
                public function bar() {
                    $fn = static function($x) {
                        return $x * 2;
                    };
                }
            }
        "}
    }

    test_lint_success! {
        name = already_static_arrow_function,
        rule = PreferStaticClosureRule,
        code = indoc! {r"
            <?php

            class Foo {
                public function bar() {
                    $fn = static fn($x) => $x * 2;
                }
            }
        "}
    }

    test_lint_success! {
        name = outside_class_context,
        rule = PreferStaticClosureRule,
        code = indoc! {r"
            <?php

            function foo() {
                $fn = fn($x) => $x * 2;
            }
        "}
    }

    test_lint_success! {
        name = closure_calls_parent_method,
        rule = PreferStaticClosureRule,
        code = indoc! {r"
            <?php

            abstract class Bar {
                public function something(): void {}
            }

            final class Foo extends Bar {
                public function something(): void {
                    $this->wrapInTransaction(function (): void {
                        parent::something();
                    });
                }

                public function wrapInTransaction(callable $func): void {
                    $func();
                }
            }
        "}
    }

    test_lint_success! {
        name = arrow_function_calls_parent_method,
        rule = PreferStaticClosureRule,
        code = indoc! {r"
            <?php

            abstract class Bar {
                public function something(): int { return 1; }
            }

            final class Foo extends Bar {
                public function something(): int {
                    $fn = fn(): int => parent::something();

                    return $fn();
                }
            }
        "}
    }

    test_lint_success! {
        name = anonymous_class_has_own_this,
        rule = PreferStaticClosureRule,
        code = indoc! {r"
            <?php

            class Foo {
                public function bar() {
                    // The outer closure should be static even though the inner
                    // anonymous class uses $this, because they have different $this
                    $fn = static function() {
                        return new class {
                            private int $value = 42;

                            public function getValue() {
                                return $this->value;
                            }
                        };
                    };
                }
            }
        "}
    }

    test_lint_failure! {
        name = closure_does_not_use_this,
        rule = PreferStaticClosureRule,
        code = indoc! {r"
            <?php

            class Foo {
                public function bar() {
                    $fn = function($x) {
                        return $x * 2;
                    };
                }
            }
        "}
    }

    test_lint_failure! {
        name = arrow_function_does_not_use_this,
        rule = PreferStaticClosureRule,
        code = indoc! {r"
            <?php

            class Foo {
                public function bar() {
                    $fn = fn($x) => $x * 2;
                }
            }
        "}
    }

    test_lint_failure! {
        name = nested_closures_do_not_use_this,
        rule = PreferStaticClosureRule,
        count = 2,
        code = indoc! {r"
            <?php

            class Foo {
                public function bar() {
                    $fn = fn() => fn($x) => $x * 2;
                }
            }
        "}
    }

    test_lint_failure! {
        name = multiple_closures_without_this,
        rule = PreferStaticClosureRule,
        count = 3,
        code = indoc! {r"
            <?php

            class Foo {
                public function bar() {
                    $fn1 = fn($x) => $x * 2;
                    $fn2 = function($x) { return $x + 1; };
                    $fn3 = fn($x) => $x - 1;
                }
            }
        "}
    }

    test_lint_failure! {
        name = outer_closure_static_but_nested_not,
        rule = PreferStaticClosureRule,
        code = indoc! {r"
            <?php

            class Foo {
                public function bar() {
                    $fn = static fn() => fn($x) => $x * 2;
                }
            }
        "}
    }
