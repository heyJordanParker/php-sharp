use indoc::indoc;
use mago_linter::rule::PreferSelfReturnTypeRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = self_return_is_ok,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            final class Box
            {
                public static function create(): self
                {
                    return new self();
                }
            }
        "}
    }

    test_lint_success! {
        name = static_return_is_ok,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            class Box
            {
                public static function create(): static
                {
                    return new static();
                }
            }
        "}
    }

    test_lint_success! {
        name = unrelated_class_return_is_ok,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            class Box
            {
                public function transform(): Other
                {
                    return new Other();
                }
            }

            class Other
            {
            }
        "}
    }

    test_lint_success! {
        name = parent_class_return_in_child_is_ok,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            class Parent_
            {
            }

            class Child extends Parent_
            {
                public function factory(): Parent_
                {
                    return new Parent_();
                }
            }
        "}
    }

    test_lint_success! {
        name = trait_self_like_is_ok,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            trait BoxTrait
            {
                public function clone_(): BoxTrait
                {
                    return $this;
                }
            }
        "}
    }

    test_lint_success! {
        name = free_function_is_ok,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            class Box
            {
            }

            function make_box(): Box
            {
                return new Box();
            }
        "}
    }

    test_lint_success! {
        name = anonymous_class_is_ok,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            class Container
            {
            }

            $c = new class {
                public function grab(): Container
                {
                    return new Container();
                }
            };
        "}
    }

    test_lint_failure! {
        name = class_name_return_is_flagged,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            final class Box
            {
                public static function create(): Box
                {
                    return new Box();
                }
            }
        "}
    }

    test_lint_failure! {
        name = nullable_class_name_return_is_flagged,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            final class Box
            {
                public static function find(): ?Box
                {
                    return null;
                }
            }
        "}
    }

    test_lint_failure! {
        name = union_containing_class_name_is_flagged,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            final class Box
            {
                public function sibling(): Box|null
                {
                    return null;
                }
            }
        "}
    }

    test_lint_success! {
        name = issue_2405_intersection_return_types_are_ignored,
        rule = PreferSelfReturnTypeRule,
        code = include_str!("../../../tests/cases/issue_2405/intersections.php"),
    }

    test_lint_fix! {
        name = issue_2405_fixes_only_union_members_outside_intersections,
        rule = PreferSelfReturnTypeRule,
        code = include_str!("../../../tests/cases/issue_2405/unions.before.php"),
        fixed = include_str!("../../../tests/cases/issue_2405/unions.after.php"),
    }

    test_lint_failure! {
        name = namespaced_class_name_return_is_flagged,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            namespace Foo;

            final class Box
            {
                public function other(): \Foo\Box
                {
                    return $this;
                }
            }
        "}
    }

    test_lint_failure! {
        name = interface_self_reference_is_flagged,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            interface Cloneable
            {
                public function duplicate(): Cloneable;
            }
        "}
    }

    test_lint_failure! {
        name = method_on_enum_self_reference_is_flagged,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            enum Color
            {
                case Red;
                case Green;

                public function with(): Color
                {
                    return $this;
                }
            }
        "}
    }

    test_lint_fix! {
        name = fix_simple_class_name_return,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            final class Box
            {
                public static function create(): Box
                {
                    return new Box();
                }
            }
        "},
        fixed = indoc! {r"
            <?php

            final class Box
            {
                public static function create(): self
                {
                    return new Box();
                }
            }
        "}
    }

    test_lint_fix! {
        name = fix_nullable_class_name_return,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            final class Box
            {
                public static function find(): ?Box
                {
                    return null;
                }
            }
        "},
        fixed = indoc! {r"
            <?php

            final class Box
            {
                public static function find(): ?self
                {
                    return null;
                }
            }
        "}
    }

    test_lint_fix! {
        name = fix_union_class_name_return,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            final class Box
            {
                public function sibling(): Box|null
                {
                    return null;
                }
            }
        "},
        fixed = indoc! {r"
            <?php

            final class Box
            {
                public function sibling(): self|null
                {
                    return null;
                }
            }
        "}
    }

    test_lint_fix! {
        name = fix_namespaced_class_name_return,
        rule = PreferSelfReturnTypeRule,
        code = indoc! {r"
            <?php

            namespace Foo;

            final class Box
            {
                public function other(): \Foo\Box
                {
                    return $this;
                }
            }
        "},
        fixed = indoc! {r"
            <?php

            namespace Foo;

            final class Box
            {
                public function other(): self
                {
                    return $this;
                }
            }
        "}
    }
