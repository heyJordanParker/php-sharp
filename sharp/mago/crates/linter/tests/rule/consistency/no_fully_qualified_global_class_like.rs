use indoc::indoc;
use mago_linter::rule::NoFullyQualifiedGlobalClassLikeRule;
use crate::harness::collect_issues;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    #[test]
    fn issue_2136_does_not_shadow_implicit_imports() {
        for (code, expected) in [
            (include_str!("../../../tests/cases/issue_2136/implicit_import.php"), 1),
            (include_str!("../../../tests/cases/issue_2136/later_references.php"), 20),
        ] {
            let issues = collect_issues::<NoFullyQualifiedGlobalClassLikeRule, fn(&mut Settings)>(code, None, None);

            assert_eq!(issues.len(), expected);
            for issue in issues {
                assert!(issue.edits.is_empty(), "The fix would shadow an existing class-like reference: {issue:?}");
                assert!(issue.help.is_some_and(|help| help.contains("manually") && help.contains("alias")));
            }
        }
    }

    test_lint_fix! {
        name = issue_2136_preserves_safe_imports,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = include_str!("../../../tests/cases/issue_2136/safe_imports.before.php"),
        fixed = include_str!("../../../tests/cases/issue_2136/safe_imports.after.php"),
    }

    test_lint_success! {
        name = imported_class_is_not_flagged,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use DateTime;

            $dt = new DateTime();
        "#}
    }

    test_lint_fix! {
        name = global_scope_single_segment_fq_drops_leading_slash,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            $dt = new \DateTime();
        "#},
        fixed = indoc! {r#"
            <?php

            $dt = new DateTime();
        "#}
    }

    test_lint_failure! {
        name = fq_instantiation_in_namespace,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $dt = new \DateTime();
        "#}
    }

    test_lint_failure! {
        name = fq_static_method_call_in_namespace,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $dt = \DateTime::createFromFormat('Y-m-d', '2024-01-01');
        "#}
    }

    test_lint_failure! {
        name = fq_class_constant_access_in_namespace,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $format = \DateTime::ATOM;
        "#}
    }

    test_lint_failure! {
        name = fq_type_hint_in_namespace,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            function foo(\DateTime $dt): void {}
        "#}
    }

    test_lint_failure! {
        name = fq_static_property_access_in_namespace,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $x = \Foo::$bar;
        "#}
    }

    test_lint_failure! {
        name = fq_first_class_callable_in_namespace,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $x = \Foo::bar(...);
        "#}
    }

    test_lint_failure! {
        name = fq_instanceof_in_namespace,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $x instanceof \Foo;
        "#}
    }

    test_lint_failure! {
        name = fq_extends_in_namespace,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            class Foo extends \Bar {}
        "#}
    }

    test_lint_failure! {
        name = fq_implements_in_namespace,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        count = 2,
        code = indoc! {r#"
            <?php

            namespace App;

            class Foo implements \Bar, \Baz {}
        "#}
    }

    test_lint_failure! {
        name = fq_attribute_in_namespace,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            #[\SomeAttribute]
            class Foo {}
        "#}
    }

    test_lint_failure! {
        name = fq_trait_use_in_namespace,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            class Foo {
                use \SomeTrait;
            }
        "#}
    }

    test_lint_fix! {
        name = fix_single_fq_adds_use_after_namespace,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $dt = new \DateTime();
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use DateTime;

            $dt = new DateTime();
        "#}
    }

    test_lint_fix! {
        name = fix_single_fq_appends_after_existing_use,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use Foo\Bar;

            $dt = new \DateTime();
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use Foo\Bar;
            use DateTime;

            $dt = new DateTime();
        "#}
    }

    test_lint_fix! {
        name = fix_uses_existing_alias_when_available,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use Foo\Bar as Baz;

            $thing = new \Foo\Bar();
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use Foo\Bar as Baz;

            $thing = new Baz();
        "#}
    }

    test_lint_fix! {
        name = fix_strips_leading_slash_when_already_in_namespace,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $thing = new \App\Thing();
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            $thing = new Thing();
        "#}
    }

    test_lint_failure! {
        name = fix_declined_when_short_name_conflicts_with_existing_import,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use Other\User;

            class Admin extends \Shop\User {}
        "#}
    }

    test_lint_failure! {
        name = fix_declined_when_short_name_conflicts_with_local_class,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            class User {}

            class Admin extends \Shop\User {}
        "#}
    }

    test_lint_fix! {
        name = fix_reuses_anchor_inside_braced_namespace,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App {
                $dt = new \DateTime();
            }
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App {

            use DateTime;
                $dt = new DateTime();
            }
        "#}
    }

    test_lint_fix! {
        name = fix_two_distinct_fqns_in_one_pass,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $a = new \DateTime();
            $b = new \Exception();
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use DateTime;

            use Exception;

            $a = new DateTime();
            $b = new Exception();
        "#}
    }

    test_lint_fix! {
        name = fix_three_fqns_in_one_pass,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $a = \Foo\A::class;
            $b = \Foo\B::class;
            $c = \Foo\C::class;
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use Foo\A;

            use Foo\B;

            use Foo\C;

            $a = A::class;
            $b = B::class;
            $c = C::class;
        "#}
    }

    test_lint_fix! {
        name = fix_many_references_to_same_fqn_one_use,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $a = new \Foo\Bar();
            $b = new \Foo\Bar();
            $c = new \Foo\Bar();
            $d = new \Foo\Bar();
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use Foo\Bar;

            $a = new Bar();
            $b = new Bar();
            $c = new Bar();
            $d = new Bar();
        "#}
    }

    test_lint_fix! {
        name = fix_appends_after_last_of_several_existing_uses,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use Foo\Alpha;
            use Foo\Beta;
            use Foo\Gamma;

            $x = new \DateTime();
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use Foo\Alpha;
            use Foo\Beta;
            use Foo\Gamma;
            use DateTime;

            $x = new DateTime();
        "#}
    }

    test_lint_fix! {
        name = global_scope_single_segment_exception_drops_leading_slash,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            throw new \RuntimeException('boom');
        "#},
        fixed = indoc! {r#"
            <?php

            throw new RuntimeException('boom');
        "#}
    }

    test_lint_fix! {
        name = fix_multiple_braced_namespaces_independent_imports,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace A {
                $x = new \Foo\Bar();
            }

            namespace B {
                $y = new \Foo\Bar();
            }
        "#},
        fixed = indoc! {r#"
            <?php

            namespace A {

            use Foo\Bar;
                $x = new Bar();
            }

            namespace B {

            use Foo\Bar;
                $y = new Bar();
            }
        "#}
    }

    test_lint_fix! {
        name = fix_fq_trait_use_in_namespace,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            class Foo {
                use \SomeTrait;
            }
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use SomeTrait;

            class Foo {
                use SomeTrait;
            }
        "#}
    }

    test_lint_failure! {
        name = fix_declined_when_short_name_conflicts_with_local_interface,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            interface User {}

            class Admin extends \Shop\User {}
        "#}
    }

    test_lint_failure! {
        name = fix_declined_when_short_name_conflicts_with_local_trait,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            namespace App;

            trait Shop {}

            class Admin {
                use \Other\Shop;
            }
        "#}
    }

    test_lint_fix! {
        name = fix_global_multi_segment_class_constant,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            declare(strict_types=1);

            return [
                'activity_model' => \ExternalPackage\Models\Activity::class,
            ];
        "#},
        fixed = indoc! {r#"
            <?php

            declare(strict_types=1);

            use ExternalPackage\Models\Activity;

            return [
                'activity_model' => Activity::class,
            ];
        "#}
    }

    test_lint_fix! {
        name = fix_global_multi_segment_no_declare,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            $x = new \Foo\Bar();
        "#},
        fixed = indoc! {r#"
            <?php

            use Foo\Bar;

            $x = new Bar();
        "#}
    }

    test_lint_fix! {
        name = fix_global_multi_segment_static_call,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            $x = \App\Services\Mailer::make();
        "#},
        fixed = indoc! {r#"
            <?php

            use App\Services\Mailer;

            $x = Mailer::make();
        "#}
    }

    test_lint_fix! {
        name = fix_global_multi_segment_extends,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            class Admin extends \Shop\User {}
        "#},
        fixed = indoc! {r#"
            <?php

            use Shop\User;

            class Admin extends User {}
        "#}
    }

    test_lint_fix! {
        name = fix_global_multi_segment_type_hint,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            function handle(\App\Models\User $user): void {}
        "#},
        fixed = indoc! {r#"
            <?php

            use App\Models\User;

            function handle(User $user): void {}
        "#}
    }

    test_lint_failure! {
        name = global_multi_segment_instanceof_is_flagged,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            $ok = $value instanceof \App\Contracts\Stateful;
        "#}
    }

    test_lint_fix! {
        name = global_single_segment_static_call_drops_leading_slash,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            $dt = \DateTime::createFromFormat('Y', '2024');
        "#},
        fixed = indoc! {r#"
            <?php

            $dt = DateTime::createFromFormat('Y', '2024');
        "#}
    }

    test_lint_fix! {
        name = global_single_segment_type_hint_drops_leading_slash,
        rule = NoFullyQualifiedGlobalClassLikeRule,
        code = indoc! {r#"
            <?php

            function at(\DateTimeImmutable $when): void {}
        "#},
        fixed = indoc! {r#"
            <?php

            function at(DateTimeImmutable $when): void {}
        "#}
    }
