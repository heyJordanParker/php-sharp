use indoc::indoc;
use mago_linter::rule::PreparedSqlRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = prepared_query,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->query($wpdb->prepare("DELETE FROM {$wpdb->posts} WHERE ID = %d", $post_id));
        "#}
    }

    test_lint_success! {
        name = literal_string_query,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->query("SELECT * FROM my_table WHERE 1=1");
        "#}
    }

    test_lint_success! {
        name = wpdb_table_property_in_string,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->get_results("SELECT * FROM {$wpdb->posts}");
        "#}
    }

    test_lint_success! {
        name = absint_escaped_variable,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->query("SELECT * FROM {$wpdb->posts} WHERE ID = " . absint($id));
        "#}
    }

    test_lint_success! {
        name = intval_escaped_variable,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->query("SELECT * FROM {$wpdb->posts} WHERE ID = " . intval($id));
        "#}
    }

    test_lint_failure! {
        name = esc_sql_not_sufficient,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->query("SELECT * FROM {$wpdb->posts} WHERE post_name = '" . esc_sql($name) . "'");
        "#}
    }

    test_lint_success! {
        name = int_cast_is_safe,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->query("SELECT * FROM {$wpdb->posts} WHERE ID = " . (int) $id);
        "#}
    }

    test_lint_failure! {
        name = variable_interpolation_in_query,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->query("SELECT * FROM {$wpdb->posts} WHERE ID = $id");
        "#}
    }

    test_lint_failure! {
        name = variable_concatenation_in_query,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->query("SELECT * FROM {$wpdb->posts} WHERE ID = " . $id);
        "#}
    }

    test_lint_failure! {
        name = raw_variable_as_query,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->query($sql);
        "#}
    }

    test_lint_failure! {
        name = get_var_needs_prepare,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->get_var("SELECT COUNT(*) FROM {$wpdb->posts} WHERE post_author = $author_id");
        "#}
    }

    test_lint_failure! {
        name = get_results_needs_prepare,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->get_results("SELECT * FROM {$wpdb->posts} WHERE post_author = $author_id");
        "#}
    }

    test_lint_failure! {
        name = get_row_needs_prepare,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->get_row("SELECT * FROM {$wpdb->posts} WHERE ID = $id");
        "#}
    }

    test_lint_failure! {
        name = get_col_needs_prepare,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->get_col("SELECT ID FROM {$wpdb->posts} WHERE post_author = $author_id");
        "#}
    }

    test_lint_failure! {
        name = dynamic_wpdb_property_is_unsafe,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->query("SELECT * FROM " . $wpdb->$table_name);
        "#}
    }

    test_lint_failure! {
        name = named_argument_needs_prepare,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->query(query: "SELECT * FROM {$wpdb->posts} WHERE ID = $id");
        "#}
    }

    test_lint_failure! {
        name = reordered_named_args_query_still_detected,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->get_results(output: OBJECT, query: "SELECT * FROM {$wpdb->posts} WHERE ID = $id");
        "#}
    }

    test_lint_success! {
        name = reordered_named_args_prepared_query_is_safe,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->get_results(output: OBJECT, query: $wpdb->prepare("SELECT * FROM {$wpdb->posts} WHERE ID = %d", $id));
        "#}
    }

    test_lint_failure! {
        name = variable_in_prepare_template,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->prepare("SELECT * FROM $table WHERE id = %d", $id);
        "#}
    }

    test_lint_success! {
        name = sprintf_with_safe_args,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->query(sprintf("SELECT * FROM {$wpdb->posts} WHERE id = %d", absint($id)));
        "#}
    }

    test_lint_failure! {
        name = sprintf_with_unsafe_args,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->query(sprintf("SELECT * FROM %s WHERE id = %d", $table, $id));
        "#}
    }

    test_lint_failure! {
        name = like_escape_is_not_safe,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->query("SELECT * FROM {$wpdb->posts} WHERE post_name LIKE '%" . like_escape($search) . "%'");
        "#}
    }

    test_lint_success! {
        name = nullsafe_wpdb_property_is_safe,
        rule = PreparedSqlRule,
        code = indoc! {r#"
            <?php

            $wpdb->get_results("SELECT * FROM {$wpdb?->posts}");
        "#}
    }
