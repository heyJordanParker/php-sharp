use indoc::indoc;

use crate::test_analysis;
use mago_analyzer::code::IssueCode;

test_analysis! {
    name = possibly_undefined_variable_from_foreach,
    code = indoc! {r#"
            <?php

            /**
             * @param array<string, string> $arr
             */
            function iter(array $arr)
            {
                $value = 1;
                unset($value);
                foreach ($arr as $key => $value) {
                    $y = 1;
                    echo 'Key: ' . $key . ', Value: ' . $value . "\n";
                    echo 'Y: ' . $y . "\n";
                }

                echo (string) $key;
                echo (string) $value;
                echo (string) $y;
            }
        "#},
    issues = [
        IssueCode::PossiblyUndefinedVariable, // $key
        IssueCode::PossiblyUndefinedVariable, // $value
        IssueCode::PossiblyUndefinedVariable, // $y
    ]
}

test_analysis! {
    name = defined_variable_from_foreach,
    code = indoc! {r#"
            <?php

            /**
             * @param non-empty-array<string, string> $arr
             */
            function iter(array $arr)
            {
                $value = 1;
                unset($value);
                foreach ($arr as $key => $value) {
                    $y = 1;
                    echo 'Key: ' . $key . ', Value: ' . $value . "\n";
                    echo 'Y: ' . $y . "\n";
                }

                echo (string) $key;
                echo (string) $value;
                echo (string) $y;
            }
        "#},
    issues = [
        IssueCode::RedundantCast, // $key is known to be a string
        IssueCode::RedundantCast, // $value is known to be a string
    ]
}
