use indoc::indoc;

use crate::test_analysis;
use mago_analyzer::code::IssueCode;

test_analysis! {
    name = clone_valid,
    code = indoc! {"
            <?php

            class Example {}

            function get_clone(Example $example): Example {
                return clone $example;
            }
        "}
}

test_analysis! {
    name = clone_maybe_invalid_valid,
    code = indoc! {"
            <?php

            class Example {}

            function get_clone(Example|string $example): Example {
                return clone $example;
            }
        "},
    issues = [
        IssueCode::PossiblyInvalidClone,
        IssueCode::InvalidReturnStatement,
    ]
}

test_analysis! {
    name = clone_enum,
    code = indoc! {"
            <?php

            enum Color { case Red; }

            function get_clone(Color $color): Color {
                return clone $color;
            }
        "},
    issues = [
        IssueCode::InvalidClone,
        IssueCode::NeverReturn,
    ]
}
