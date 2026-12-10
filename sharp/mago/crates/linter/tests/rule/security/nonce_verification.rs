use indoc::indoc;
use mago_linter::rule::NonceVerificationRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = nonce_before_post_access,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function process_form() {
                wp_verify_nonce($_POST['_wpnonce'], 'my_action');
                $name = sanitize_text_field($_POST['name']);
            }
        "}
    }

    test_lint_success! {
        name = check_admin_referer_is_valid,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function process_form() {
                check_admin_referer('my_action');
                $name = $_POST['name'];
            }
        "}
    }

    test_lint_success! {
        name = check_ajax_referer_is_valid,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function handle_ajax() {
                check_ajax_referer('my_action', 'nonce');
                $data = $_POST['data'];
            }
        "}
    }

    test_lint_failure! {
        name = post_access_without_nonce,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function process_form() {
                $name = $_POST['name'];
                update_option('name', $name);
            }
        "}
    }

    test_lint_failure! {
        name = get_access_without_nonce,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function process_form() {
                $page = $_GET['page'];
            }
        "}
    }

    test_lint_failure! {
        name = request_access_without_nonce,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function process_form() {
                $action = $_REQUEST['action'];
            }
        "}
    }

    test_lint_failure! {
        name = files_access_without_nonce,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function upload_handler() {
                $file = $_FILES['upload'];
            }
        "}
    }

    test_lint_failure! {
        name = post_access_before_nonce,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function process_form() {
                $name = $_POST['name'];
                wp_verify_nonce($_POST['_wpnonce'], 'my_action');
            }
        "}
    }

    test_lint_success! {
        name = isset_check_is_exempt,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function check_form() {
                if (isset($_POST['name'])) {
                    // just checking existence
                }
            }
        "}
    }

    test_lint_success! {
        name = empty_check_is_exempt,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function check_form() {
                if (empty($_POST['name'])) {
                    return;
                }
            }
        "}
    }

    test_lint_success! {
        name = unset_is_exempt,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function cleanup() {
                unset($_POST['temp']);
            }
        "}
    }

    test_lint_success! {
        name = assignment_overwrite_is_exempt,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function reset_post() {
                $_POST = [];
            }
        "}
    }

    test_lint_success! {
        name = custom_nonce_function,
        rule = NonceVerificationRule,
        settings = |s: &mut Settings| {
            s.rules.nonce_verification.config.custom_nonce_functions = vec!["my_verify_nonce".to_string()];
        },
        code = indoc! {r"
            <?php

            function process_form() {
                my_verify_nonce('my_action');
                $name = $_POST['name'];
            }
        "}
    }

    test_lint_success! {
        name = type_test_is_exempt,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function check_type() {
                if (is_array($_POST['items'])) {
                    // type check only
                }
            }
        "}
    }

    test_lint_success! {
        name = comparison_is_exempt,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function check_action() {
                if ($_POST['action'] === 'save') {
                    // comparison only
                }
            }
        "}
    }

    test_lint_success! {
        name = in_array_is_exempt,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function check_valid() {
                if (in_array($_POST['action'], ['save', 'delete'], true)) {
                    // array comparison only
                }
            }
        "}
    }

    test_lint_failure! {
        name = sanitize_without_nonce_is_flagged,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            function sanitize_only() {
                $name = sanitize_text_field($_POST['name']);
            }
        "}
    }

    test_lint_success! {
        name = closure_with_nonce,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            $handler = function() {
                wp_verify_nonce($_POST['_wpnonce'], 'action');
                $data = $_POST['data'];
            };
        "}
    }

    test_lint_failure! {
        name = closure_without_nonce,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            $handler = function() {
                $data = $_POST['data'];
            };
        "}
    }

    test_lint_failure! {
        name = arrow_fn_without_nonce,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            $handler = fn() => process_post($_POST['x']);
        "}
    }

    test_lint_success! {
        name = arrow_fn_with_isset,
        rule = NonceVerificationRule,
        code = indoc! {r"
            <?php

            $check = fn() => isset($_POST['x']);
        "}
    }
