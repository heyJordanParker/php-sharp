use indoc::indoc;

use crate::test_analysis;
use mago_analyzer::code::IssueCode;

test_analysis! {
    name = pipe_expression_too_many_args,
    code = indoc! {r#"
            <?php

            function do_nothing(): void { return; }

            "foo" |> do_nothing(...);
        "#},
    issues = [
        IssueCode::TooManyArguments,
    ],
}

test_analysis! {
    name = pipe_expression_too_few_args,
    code = indoc! {r#"
            <?php

            function do_nothing(int $_a, int $_b): void { return; }

            "foo" |> do_nothing(...);
        "#},
    issues = [
        IssueCode::InvalidArgument, // "foo" is not an int
        IssueCode::TooFewArguments,
    ],
}

test_analysis! {
    name = pipe_expression_exact_args,
    code = indoc! {"
            <?php

            function do_nothing(int $_a): void { return; }

            123 |> do_nothing(...);
        "},
}
