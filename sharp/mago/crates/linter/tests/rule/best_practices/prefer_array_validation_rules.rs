use indoc::indoc;
use mago_linter::rule::PreferArrayValidationRulesRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = pipe_delimited_rule_string,
        rule = PreferArrayValidationRulesRule,
        count = 2,
        code = indoc! {r"
            <?php

            class StoreUserRequest
            {
                public function rules(): array
                {
                    return [
                        'name' => 'required|string|max:255',
                        'email' => 'required|email',
                    ];
                }
            }
        "}
    }

    test_lint_success! {
        name = array_rules,
        rule = PreferArrayValidationRulesRule,
        code = indoc! {r"
            <?php

            class StoreUserRequest
            {
                public function rules(): array
                {
                    return [
                        'name' => ['required', 'string'],
                    ];
                }
            }
        "}
    }

    test_lint_success! {
        name = single_rule_string,
        rule = PreferArrayValidationRulesRule,
        code = indoc! {r"
            <?php

            class StoreUserRequest
            {
                public function rules(): array
                {
                    return [
                        'name' => 'required',
                    ];
                }
            }
        "}
    }

    test_lint_success! {
        name = regex_rule_not_split,
        rule = PreferArrayValidationRulesRule,
        code = indoc! {r"
            <?php

            class StoreUserRequest
            {
                public function rules(): array
                {
                    return [
                        'slug' => 'required|regex:/^[a-z]+|[0-9]+$/',
                    ];
                }
            }
        "}
    }

    test_lint_success! {
        name = pipe_string_outside_rules_method,
        rule = PreferArrayValidationRulesRule,
        code = indoc! {r"
            <?php

            class Report
            {
                public function build(): array
                {
                    return [
                        'label' => 'left|right',
                    ];
                }
            }
        "}
    }

    test_lint_fix! {
        name = fix_pipe_string_to_array,
        rule = PreferArrayValidationRulesRule,
        code = indoc! {r"
            <?php

            class StoreUserRequest
            {
                public function rules(): array
                {
                    return [
                        'name' => 'required|string|max:255',
                    ];
                }
            }
        "},
        fixed = indoc! {r"
            <?php

            class StoreUserRequest
            {
                public function rules(): array
                {
                    return [
                        'name' => ['required', 'string', 'max:255'],
                    ];
                }
            }
        "}
    }
