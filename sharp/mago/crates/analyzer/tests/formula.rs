use mago_analyzer::code::IssueCode;
use mago_analyzer::settings::Settings;

use crate::test_analysis;

const RANGES: &str = "<?php
    /** @param int<1, 9>|int<21, 29> $_ */
    function takes_a_range(int $_): void {}

    function run(int $x): void {
        $ok = ($x > 0 && $x < 10) || ($x > 20 && $x < 30);

        if ($ok) {
            takes_a_range($x);
        }
    }
";

test_analysis! {
    name = a_variable_holding_a_disjunction_narrows_each_variable_the_disjunction_names,
    code = RANGES
}

test_analysis! {
    name = a_disjunction_over_the_formula_size_threshold_is_refused_as_too_complex_and_narrows_nothing,
    settings = Settings { formula_size_threshold: 3, ..Default::default() },
    code = RANGES,
    issues = [IssueCode::ExpressionIsTooComplex, IssueCode::PossiblyInvalidArgument]
}
