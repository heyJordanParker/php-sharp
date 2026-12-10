use indoc::indoc;
use mago_linter::rule::NoFullyQualifiedGlobalFunctionRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = imported_function_is_not_flagged,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use function strlen;

            $length = strlen("hello");
        "#}
    }

    test_lint_success! {
        name = unqualified_function_is_not_flagged,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $length = strlen("hello");
        "#}
    }

    test_lint_fix! {
        name = global_scope_fq_function_drops_leading_slash,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            $length = \strlen("hello");
        "#},
        fixed = indoc! {r#"
            <?php

            $length = strlen("hello");
        "#}
    }

    test_lint_fix! {
        name = global_scope_namespaced_function_is_imported,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            $r = \App\Support\camel_case("foo_bar");
        "#},
        fixed = indoc! {r#"
            <?php

            use function App\Support\camel_case;

            $r = camel_case("foo_bar");
        "#}
    }

    test_lint_failure! {
        name = fq_function_call_in_namespace,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $length = \strlen("hello");
        "#}
    }

    test_lint_failure! {
        name = fq_function_partial_application_in_namespace,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $fn = \strlen(...);
        "#}
    }

    test_lint_fix! {
        name = fix_fq_function_adds_use_function,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $length = \strlen("hello");
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use function strlen;

            $length = strlen("hello");
        "#}
    }

    test_lint_fix! {
        name = fix_fq_function_appends_after_existing_use_function,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use function array_map;

            $length = \strlen("hello");
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use function array_map;
            use function strlen;

            $length = strlen("hello");
        "#}
    }

    test_lint_fix! {
        name = fix_three_fq_functions_in_one_pass,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $a = \strlen("a");
            $b = \strtoupper("b");
            $c = \trim("c");
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use function strlen;

            use function strtoupper;

            use function trim;

            $a = strlen("a");
            $b = strtoupper("b");
            $c = trim("c");
        "#}
    }

    test_lint_fix! {
        name = fix_many_calls_to_same_fq_function_one_use,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $a = \strlen("a");
            $b = \strlen("b");
            $c = \strlen("c");
            $d = \strlen("d");
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use function strlen;

            $a = strlen("a");
            $b = strlen("b");
            $c = strlen("c");
            $d = strlen("d");
        "#}
    }

    test_lint_failure! {
        name = fix_declined_when_short_name_conflicts_with_local_function,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            function strlen(string $s): int { return 0; }

            $a = \strlen("a");
        "#}
    }

    test_lint_failure! {
        name = fix_declined_when_short_name_conflicts_with_existing_use_function,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use function Other\strlen;

            $a = \strlen("a");
        "#}
    }

    test_lint_fix! {
        name = fix_fq_function_appends_after_last_existing_use_function,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use function array_map;
            use function array_filter;
            use function array_reduce;

            $length = \strlen("hello");
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use function array_map;
            use function array_filter;
            use function array_reduce;
            use function strlen;

            $length = strlen("hello");
        "#}
    }

    test_lint_fix! {
        name = fix_fq_function_in_multiple_braced_namespaces_independent,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace A {
                $x = \strlen("a");
            }

            namespace B {
                $y = \strlen("b");
            }
        "#},
        fixed = indoc! {r#"
            <?php

            namespace A {

            use function strlen;
                $x = strlen("a");
            }

            namespace B {

            use function strlen;
                $y = strlen("b");
            }
        "#}
    }

    test_lint_success! {
        name = fq_function_via_existing_aliased_use_is_not_flagged_after_rewrite,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use function strlen as length;

            $n = length("hello");
        "#}
    }

    test_lint_failure! {
        name = fq_function_with_existing_alias_for_different_name_still_flagged_but_conflict_blocks_fix,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use function Other\something as strlen;

            $n = \strlen("hello");
        "#}
    }

    test_lint_success! {
        name = short_call_in_global_is_not_flagged,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            $n = strlen("x");
        "#}
    }

    test_lint_failure! {
        name = fq_function_partial_application_in_namespace_flagged,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $fn = \strlen(...);
        "#}
    }

    test_lint_fix! {
        name = fix_fq_function_partial_application_adds_use,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $fn = \strlen(...);
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use function strlen;

            $fn = strlen(...);
        "#}
    }

    test_lint_success! {
        name = fq_function_in_nested_sub_namespace_with_matching_current_is_handled,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App\Sub;

            use function Other\helper;

            $x = helper();
        "#}
    }

    test_lint_fix! {
        name = namespaced_fix_imports_namespace_and_prefixes_call,
        rule = NoFullyQualifiedGlobalFunctionRule,
        settings = |s: &mut Settings| {
            s.rules.no_fully_qualified_global_function.config.namespaced = true;
        },
        code = indoc! {r#"
            <?php

            namespace App;

            $a = \Psl\Str\length($s);
            $b = \Psl\Str\Byte\length($s);
            $c = \Psl\Str\Grapheme\length($s);
            $a = \Psl\Str\length($s);
            $b = \Psl\Str\Byte\length($s);
            $c = \Psl\Str\Grapheme\length($s);
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use Psl\Str;

            use Psl\Str\Byte;

            use Psl\Str\Grapheme;

            $a = Str\length($s);
            $b = Byte\length($s);
            $c = Grapheme\length($s);
            $a = Str\length($s);
            $b = Byte\length($s);
            $c = Grapheme\length($s);
        "#}
    }

    test_lint_fix! {
        name = namespaced_fix_uses_function_import_when_no_namespace,
        rule = NoFullyQualifiedGlobalFunctionRule,
        settings = |s: &mut Settings| {
            s.rules.no_fully_qualified_global_function.config.namespaced = true;
        },
        code = indoc! {r#"
            <?php

            namespace App;

            $n = \strlen("x");
            $n = \strlen("x");
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use function strlen;

            $n = strlen("x");
            $n = strlen("x");
        "#}
    }

    test_lint_fix! {
        name = namespaced_fix_reuses_existing_namespace_import,
        rule = NoFullyQualifiedGlobalFunctionRule,
        settings = |s: &mut Settings| {
            s.rules.no_fully_qualified_global_function.config.namespaced = true;
        },
        code = indoc! {r#"
            <?php

            namespace App;

            use Psl\Str;

            $n = \Psl\Str\length($s);
            $n = \Psl\Str\length($s);
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use Psl\Str;

            $n = Str\length($s);
            $n = Str\length($s);
        "#}
    }

    test_lint_fix! {
        name = namespaced_fix_uses_existing_aliased_namespace_import,
        rule = NoFullyQualifiedGlobalFunctionRule,
        settings = |s: &mut Settings| {
            s.rules.no_fully_qualified_global_function.config.namespaced = true;
        },
        code = indoc! {r#"
            <?php

            namespace App;

            use Psl\Str as S;

            $n = \Psl\Str\length($s);
            $n = \Psl\Str\length($s);
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use Psl\Str as S;

            $n = S\length($s);
            $n = S\length($s);
        "#}
    }

    test_lint_success! {
        name = namespaced_unqualified_namespace_prefixed_call_is_not_flagged,
        rule = NoFullyQualifiedGlobalFunctionRule,
        settings = |s: &mut Settings| {
            s.rules.no_fully_qualified_global_function.config.namespaced = true;
        },
        code = indoc! {r#"
            <?php

            namespace App;

            use Psl\Str;

            $n = Str\length($s);
        "#}
    }

    test_lint_fix! {
        name = namespaced_fix_migrates_use_function_to_namespace_import,
        rule = NoFullyQualifiedGlobalFunctionRule,
        settings = |s: &mut Settings| {
            s.rules.no_fully_qualified_global_function.config.namespaced = true;
        },
        code = indoc! {r#"
            <?php

            namespace App;

            use function Psl\invariant;

            invariant($x, 'msg');
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;


            use Psl;

            Psl\invariant($x, 'msg');
        "#}
    }

    test_lint_fix! {
        name = namespaced_fix_migrates_use_function_with_nested_namespace,
        rule = NoFullyQualifiedGlobalFunctionRule,
        settings = |s: &mut Settings| {
            s.rules.no_fully_qualified_global_function.config.namespaced = true;
        },
        code = indoc! {r#"
            <?php

            namespace App;

            use function Psl\Str\length;

            $n = length($s);
            $m = length($t);
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;


            use Psl\Str;

            $n = Str\length($s);
            $m = Str\length($t);
        "#}
    }

    test_lint_fix! {
        name = namespaced_fix_migrates_multiple_functions_from_same_namespace,
        rule = NoFullyQualifiedGlobalFunctionRule,
        settings = |s: &mut Settings| {
            s.rules.no_fully_qualified_global_function.config.namespaced = true;
        },
        code = indoc! {r#"
            <?php

            declare(strict_types=1);

            use function Some\Ns\bar;
            use function Some\Ns\baz;
            use function Some\Ns\foo;

            function foobarbaz(): void
            {
                foo();
                foo(bar());
                foo(bar(baz()));
            }
        "#},
        fixed = indoc! {r#"
            <?php

            declare(strict_types=1);




            use Some\Ns;

            function foobarbaz(): void
            {
                Ns\foo();
                Ns\foo(Ns\bar());
                Ns\foo(Ns\bar(Ns\baz()));
            }
        "#}
    }

    test_lint_fix! {
        name = namespaced_fix_migrates_use_function_reuses_existing_namespace_import,
        rule = NoFullyQualifiedGlobalFunctionRule,
        settings = |s: &mut Settings| {
            s.rules.no_fully_qualified_global_function.config.namespaced = true;
        },
        code = indoc! {r#"
            <?php

            namespace App;

            use Psl\Str;
            use function Psl\Str\length;

            $n = length($s);
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use Psl\Str;


            $n = Str\length($s);
        "#}
    }

    test_lint_success! {
        name = namespaced_bare_use_function_for_global_function_is_not_migrated,
        rule = NoFullyQualifiedGlobalFunctionRule,
        settings = |s: &mut Settings| {
            s.rules.no_fully_qualified_global_function.config.namespaced = true;
        },
        code = indoc! {r#"
            <?php

            namespace App;

            use function strlen;

            $n = strlen("x");
        "#}
    }

    test_lint_success! {
        name = unnamespaced_bare_use_function_call_is_not_flagged,
        rule = NoFullyQualifiedGlobalFunctionRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use function Psl\invariant;

            invariant($x, 'msg');
        "#}
    }
