use mago_linter::rule::NoRedundantIssetRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = single_arg,
        rule = NoRedundantIssetRule,
        code = r"<?php isset($a);"
    }

    test_lint_success! {
        name = unrelated_args,
        rule = NoRedundantIssetRule,
        code = r"<?php isset($a, $b);"
    }

    test_lint_success! {
        name = sibling_accesses,
        rule = NoRedundantIssetRule,
        code = r"<?php isset($d['a'], $d['b']);"
    }

    test_lint_success! {
        name = different_roots,
        rule = NoRedundantIssetRule,
        code = r"<?php isset($a['x'], $b['x']);"
    }

    test_lint_success! {
        name = different_property_chains,
        rule = NoRedundantIssetRule,
        code = r"<?php isset($a->x, $a->y);"
    }

    test_lint_success! {
        name = dynamic_property_not_compared,
        rule = NoRedundantIssetRule,
        code = r"<?php isset($a->{$x}, $a->{$x}->y);"
    }

    test_lint_success! {
        name = variable_array_index_not_compared,
        rule = NoRedundantIssetRule,
        code = r"<?php isset($a[$x], $a[$x]['y']);"
    }

    test_lint_failure! {
        name = integer_index_chain,
        rule = NoRedundantIssetRule,
        code = r"<?php isset($a[0], $a[0][1]);"
    }

    test_lint_failure! {
        name = simple_chain,
        rule = NoRedundantIssetRule,
        code = r"<?php isset($d, $d['first']);"
    }

    test_lint_failure! {
        name = deep_chain,
        rule = NoRedundantIssetRule,
        code = r"<?php isset($d, $d['first'], $d['first']['second']);"
    }

    test_lint_failure! {
        name = reverse_order,
        rule = NoRedundantIssetRule,
        code = r"<?php isset($d['first']['second'], $d['first'], $d);"
    }

    test_lint_failure! {
        name = property_chain,
        rule = NoRedundantIssetRule,
        code = r"<?php isset($o, $o->foo);"
    }

    test_lint_failure! {
        name = mixed_chain,
        rule = NoRedundantIssetRule,
        code = r"<?php isset($d, $d['first']['second']);"
    }

    test_lint_failure! {
        name = duplicate,
        rule = NoRedundantIssetRule,
        code = r"<?php isset($d, $d);"
    }

    test_lint_failure! {
        name = mixed_property_and_array,
        rule = NoRedundantIssetRule,
        code = r"<?php isset($foo, $foo->bar, $foo->bar->baz, $foo->bar->baz['x'], $foo->bar->baz['x']['y']);"
    }
