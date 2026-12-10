use mago_linter::rule::PreferAnonymousMigrationRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = anonymous_migration,
        rule = PreferAnonymousMigrationRule,
        code = r#"
            <?php

            use Illuminate\Database\Migrations\Migration;

            return new class extends Migration {
                public function up(): void {}
                public function down(): void {}
            };
        "#
    }

    test_lint_success! {
        name = class_not_extending_migration,
        rule = PreferAnonymousMigrationRule,
        code = r#"
            <?php

            class MyService {
                public function run(): void {}
            }
        "#
    }

    test_lint_success! {
        name = class_extending_other,
        rule = PreferAnonymousMigrationRule,
        code = r#"
            <?php

            class MyController extends BaseController {
                public function index(): void {}
            }
        "#
    }

    test_lint_failure! {
        name = named_class_extends_migration,
        rule = PreferAnonymousMigrationRule,
        code = r#"
            <?php

            use Illuminate\Database\Migrations\Migration;

            class CreateUsersTable extends Migration {
                public function up(): void {}
                public function down(): void {}
            }
        "#
    }

    test_lint_failure! {
        name = named_class_extends_fqn_migration,
        rule = PreferAnonymousMigrationRule,
        code = r#"
            <?php

            class CreatePostsTable extends \Illuminate\Database\Migrations\Migration {
                public function up(): void {}
                public function down(): void {}
            }
        "#
    }
