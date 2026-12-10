use indoc::indoc;
use mago_linter::rule::NoRedundantElseRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = if_returns_then_else_block,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            function process($user) {
                if (!$user->isVerified()) {
                    return;
                } else {
                    $user->login();
                }
            }
        "#}
    }

    test_lint_failure! {
        name = if_throws_then_else_block,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            function process($x) {
                if ($x === null) {
                    throw new InvalidArgumentException();
                } else {
                    do_something($x);
                }
            }
        "#}
    }

    test_lint_failure! {
        name = if_exit_then_else_block,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($fatal) {
                exit(1);
            } else {
                continue_running();
            }
        "#}
    }

    test_lint_failure! {
        name = if_die_then_else_block,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($fatal) {
                die('boom');
            } else {
                keep_going();
            }
        "#}
    }

    test_lint_failure! {
        name = if_continue_in_loop,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            foreach ($items as $i) {
                if ($i->skip) {
                    continue;
                } else {
                    handle($i);
                }
            }
        "#}
    }

    test_lint_failure! {
        name = if_break_in_loop,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            while ($cond) {
                if ($done) {
                    break;
                } else {
                    step();
                }
            }
        "#}
    }

    test_lint_failure! {
        name = if_throw_in_parens_then_else,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($x === null) {
                (throw new InvalidArgumentException());
            } else {
                use_value($x);
            }
        "#}
    }

    test_lint_failure! {
        name = if_ternary_both_branches_throw_then_else,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($x === null) {
                $useA ? throw new ErrorA() : throw new ErrorB();
            } else {
                use_value($x);
            }
        "#}
    }

    test_lint_failure! {
        name = if_match_all_arms_terminate_then_else,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($x === null) {
                match ($code) {
                    1 => throw new ErrorA(),
                    2 => throw new ErrorB(),
                    default => exit(1),
                };
            } else {
                use_value($x);
            }
        "#}
    }

    test_lint_failure! {
        name = if_nested_ternary_in_match_arm_terminates,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($bad) {
                match ($code) {
                    1 => throw new ErrorA(),
                    default => $useDie ? die('x') : exit(1),
                };
            } else {
                keep_going();
            }
        "#}
    }

    test_lint_success! {
        name = if_ternary_one_branch_continues_is_kept,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($x === null) {
                $useA ? throw new ErrorA() : log_warning();
            } else {
                use_value($x);
            }
        "#}
    }

    test_lint_success! {
        name = if_match_arm_does_not_terminate_is_kept,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($bad) {
                match ($code) {
                    1 => throw new ErrorA(),
                    default => log_warning(),
                };
            } else {
                keep_going();
            }
        "#}
    }

    test_lint_success! {
        name = if_short_ternary_does_not_always_terminate,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($bad) {
                $value ?: throw new InvalidArgumentException();
            } else {
                keep_going();
            }
        "#}
    }

    test_lint_failure! {
        name = if_assignment_to_throw_then_else,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($bad) {
                $error = throw new RuntimeException();
            } else {
                keep_going();
            }
        "#}
    }

    test_lint_failure! {
        name = if_property_assignment_to_throw_then_else,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($bad) {
                $this->error = throw new RuntimeException();
            } else {
                keep_going();
            }
        "#}
    }

    test_lint_failure! {
        name = if_array_assignment_to_throw_then_else,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($bad) {
                $errors[$key] = throw new RuntimeException();
            } else {
                keep_going();
            }
        "#}
    }

    test_lint_failure! {
        name = if_compound_assignment_to_throw_then_else,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($bad) {
                $count += throw new RuntimeException();
            } else {
                keep_going();
            }
        "#}
    }

    test_lint_failure! {
        name = if_unary_not_over_throw_then_else,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($bad) {
                !(throw new RuntimeException());
            } else {
                keep_going();
            }
        "#}
    }

    test_lint_failure! {
        name = if_unary_negate_over_die_then_else,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($bad) {
                -(die('boom'));
            } else {
                keep_going();
            }
        "#}
    }

    test_lint_failure! {
        name = if_match_scrutinee_throws_then_else,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($bad) {
                match (throw new RuntimeException()) {
                    1 => 'a',
                    default => 'b',
                };
            } else {
                keep_going();
            }
        "#}
    }

    test_lint_failure! {
        name = if_function_call_with_terminating_arg_then_else,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($bad) {
                handle($ctx, throw new RuntimeException(), $extra);
            } else {
                keep_going();
            }
        "#}
    }

    test_lint_success! {
        name = if_function_call_without_terminating_arg_is_kept,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($bad) {
                handle($ctx, $error, $extra);
            } else {
                keep_going();
            }
        "#}
    }

    test_lint_success! {
        name = if_assignment_to_non_terminating_rhs_is_kept,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($bad) {
                $error = build_error();
            } else {
                keep_going();
            }
        "#}
    }

    test_lint_success! {
        name = if_without_else_is_fine,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            function process($user) {
                if (!$user->isVerified()) {
                    return;
                }

                $user->login();
            }
        "#}
    }

    test_lint_success! {
        name = if_does_not_terminate_so_else_kept,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($a) {
                do_a();
            } else {
                do_b();
            }
        "#}
    }

    test_lint_failure! {
        name = if_with_elseif_chain_is_flagged,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($a) {
                return;
            } elseif ($b) {
                handle_b();
            } else {
                handle_other();
            }
        "#}
    }

    test_lint_fix! {
        name = fix_promotes_elseif_to_if,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($a) {
                return;
            } elseif ($b) {
                handle_b();
            } else {
                handle_other();
            }
        "#},
        fixed = indoc! {r#"
            <?php

            if ($a) {
                return;
            }

            if ($b) {
                handle_b();
            } else {
                handle_other();
            }
        "#}
    }

    test_lint_success! {
        name = if_body_terminates_partially_only,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($a) {
                if ($b) {
                    return;
                }
                fallthrough();
            } else {
                handle();
            }
        "#}
    }

    test_lint_fix! {
        name = fix_block_else,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            function process($user) {
                if (!$user->isVerified()) {
                    return;
                } else {
                    $user->login();
                }
            }
        "#},
        fixed = indoc! {r#"
            <?php

            function process($user) {
                if (!$user->isVerified()) {
                    return;
                }

                    $user->login();
            }
        "#}
    }

    test_lint_fix! {
        name = fix_empty_else_block_is_dropped,
        rule = NoRedundantElseRule,
        code = indoc! {r#"
            <?php

            if ($x) {
                return;
            } else {}
        "#},
        fixed = indoc! {r#"
            <?php

            if ($x) {
                return;
            }
        "#}
    }
