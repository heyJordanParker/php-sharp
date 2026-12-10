use indoc::indoc;
use mago_linter::rule::ValidatedSanitizedInputRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = validated_unslashed_sanitized,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_input() {
                if (isset($_POST['name'])) {
                    $name = sanitize_text_field(wp_unslash($_POST['name']));
                }
            }
        "}
    }

    test_lint_success! {
        name = absint_is_valid_sanitizer,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_input() {
                $id = absint($_POST['id']);
            }
        "}
    }

    test_lint_success! {
        name = intval_is_valid_sanitizer,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_input() {
                $id = intval($_GET['id']);
            }
        "}
    }

    test_lint_success! {
        name = int_cast_is_valid,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_input() {
                $id = (int) $_POST['id'];
            }
        "}
    }

    test_lint_failure! {
        name = no_sanitization,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_input() {
                $name = $_POST['name'];
            }
        "}
    }

    test_lint_success! {
        name = isset_is_not_flagged,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function check_input() {
                if (isset($_POST['name'])) {
                    // validation only
                }
            }
        "}
    }

    test_lint_success! {
        name = empty_is_not_flagged,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function check_input() {
                if (empty($_POST['name'])) {
                    return;
                }
            }
        "}
    }

    test_lint_success! {
        name = comparison_is_exempt,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function check_action() {
                if ($_POST['action'] === 'save') {
                    // comparison
                }
            }
        "}
    }

    test_lint_success! {
        name = type_check_is_exempt,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function check_items() {
                if (is_array($_POST['items'])) {
                    // type check
                }
            }
        "}
    }

    test_lint_failure! {
        name = server_var_needs_sanitization,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function get_host() {
                $host = $_SERVER['HTTP_HOST'];
            }
        "}
    }

    test_lint_failure! {
        name = cookie_needs_sanitization,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function get_session() {
                $session = $_COOKIE['session'];
            }
        "}
    }

    test_lint_success! {
        name = custom_sanitization_function,
        rule = ValidatedSanitizedInputRule,
        settings = |s: &mut Settings| {
            s.rules.validated_sanitized_input.config.custom_sanitization_functions = vec!["my_sanitize".to_string()];
        },
        code = indoc! {r"
            <?php

            function handle_input() {
                $name = my_sanitize(wp_unslash($_POST['name']));
            }
        "}
    }

    test_lint_failure! {
        name = wp_unslash_alone_is_not_sanitizer,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_input() {
                $name = wp_unslash($_POST['name']);
            }
        "}
    }

    test_lint_failure! {
        name = wp_kses_allowed_html_arg_not_sanitized,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_content() {
                $content = wp_kses('safe content', $_POST['allowed_tags']);
            }
        "}
    }

    test_lint_success! {
        name = wp_kses_content_arg_is_sanitized,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_content() {
                $content = wp_kses(wp_unslash($_POST['content']), 'post');
            }
        "}
    }

    test_lint_success! {
        name = wp_kses_post_is_valid,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_content() {
                $content = wp_kses_post(wp_unslash($_POST['content']));
            }
        "}
    }

    test_lint_success! {
        name = sanitize_meta_value_arg_is_sanitized,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_meta() {
                $value = sanitize_meta('my_key', wp_unslash($_POST['value']), 'post');
            }
        "}
    }

    test_lint_failure! {
        name = sanitize_meta_key_arg_is_not_sanitized,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_meta() {
                $value = sanitize_meta($_POST['key'], 'safe_value', 'post');
            }
        "}
    }

    test_lint_success! {
        name = sanitize_option_value_arg_is_sanitized,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_option() {
                $value = sanitize_option('my_option', wp_unslash($_POST['value']));
            }
        "}
    }

    test_lint_failure! {
        name = sanitize_option_name_arg_is_not_sanitized,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_option() {
                $value = sanitize_option($_GET['option'], 'safe_value');
            }
        "}
    }

    test_lint_failure! {
        name = sanitize_without_unslash_is_flagged,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_input() {
                $name = sanitize_text_field($_POST['name']);
            }
        "}
    }

    test_lint_success! {
        name = custom_unslash_sanitizer_without_wp_unslash,
        rule = ValidatedSanitizedInputRule,
        settings = |s: &mut Settings| {
            s.rules.validated_sanitized_input.config.custom_unslash_sanitization_functions = vec!["my_unslash_sanitize".to_string()];
        },
        code = indoc! {r"
            <?php

            function handle_input() {
                $name = my_unslash_sanitize($_POST['name']);
            }
        "}
    }

    test_lint_failure! {
        name = sanitize_option_reordered_named_args_option_not_sanitized,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_option() {
                $value = sanitize_option(value: 'safe', option: $_GET['option']);
            }
        "}
    }

    test_lint_success! {
        name = sanitize_option_reordered_named_args_value_is_sanitized,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_option() {
                $value = sanitize_option(option: 'my_option', value: wp_unslash($_POST['value']));
            }
        "}
    }

    test_lint_failure! {
        name = sanitize_meta_reordered_named_args_key_not_sanitized,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_meta() {
                $value = sanitize_meta(meta_value: 'safe', meta_key: $_POST['key'], meta_type: 'post');
            }
        "}
    }

    test_lint_success! {
        name = sanitize_key_no_unslash_needed,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_input() {
                $key = sanitize_key($_POST['key']);
            }
        "}
    }

    test_lint_success! {
        name = boolval_no_unslash_needed,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_input() {
                $flag = boolval($_POST['flag']);
            }
        "}
    }

    test_lint_success! {
        name = filter_input_is_valid_sanitizer,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_input() {
                $val = filter_input(INPUT_POST, 'field', FILTER_SANITIZE_STRING);
            }
        "}
    }

    test_lint_success! {
        name = wp_strip_all_tags_with_unslash,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_input() {
                $html = wp_strip_all_tags(wp_unslash($_POST['html']));
            }
        "}
    }

    test_lint_success! {
        name = stripslashes_deep_is_valid_unslash,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function handle_input() {
                $name = sanitize_text_field(stripslashes_deep($_POST['name']));
            }
        "}
    }

    test_lint_failure! {
        name = closure_without_sanitization,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            $handler = function() {
                $name = $_POST['name'];
            };
        "}
    }

    test_lint_success! {
        name = closure_with_sanitization,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            $handler = function() {
                $name = sanitize_text_field(wp_unslash($_POST['name']));
            };
        "}
    }

    test_lint_failure! {
        name = arrow_function_without_sanitization,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            $handler = fn() => $_POST['name'];
        "}
    }

    test_lint_success! {
        name = arrow_function_with_sanitization,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            $handler = fn() => sanitize_text_field(wp_unslash($_POST['name']));
        "}
    }

    test_lint_success! {
        name = wp_verify_nonce_does_not_flag,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function process_form() {
                if (!wp_verify_nonce($_POST['_wpnonce'], 'my_action')) {
                    wp_die('Security check failed');
                }
            }
        "}
    }

    test_lint_success! {
        name = check_admin_referer_does_not_flag,
        rule = ValidatedSanitizedInputRule,
        code = indoc! {r"
            <?php

            function process_admin() {
                check_admin_referer('my_action', $_POST['_wpnonce']);
            }
        "}
    }
