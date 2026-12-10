use indoc::indoc;
use mago_linter::rule::NoUnescapedOutputRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = translated_and_escaped_output_is_safe,
        rule = NoUnescapedOutputRule,
        code = indoc! {r#"
            <?php

            echo esc_html__( 'Hello', 'my-plugin' );
            echo wp_json_encode( $data );
            echo absint( $count );
            ?>
            <span><?= esc_attr( $title ) ?></span>
        "#}
    }

    test_lint_success! {
        name = namespaced_escaping_call_is_safe,
        rule = NoUnescapedOutputRule,
        code = indoc! {r"
            <?php

            namespace App;

            echo Esc_Html( $title );
        "}
    }

    test_lint_failure! {
        name = echo_tag_output_is_checked,
        rule = NoUnescapedOutputRule,
        code = indoc! {r"
            <?php $title = $_GET['title']; ?>
            <h1><?= $title ?></h1>
        "}
    }

    test_lint_failure! {
        name = non_html_escaping_is_not_safe,
        rule = NoUnescapedOutputRule,
        count = 3,
        code = indoc! {r"
            <?php

            echo esc_sql( $_GET['q'] );
            echo esc_url_raw( $url );
            echo filter_input( INPUT_GET, 'q' );
        "}
    }
