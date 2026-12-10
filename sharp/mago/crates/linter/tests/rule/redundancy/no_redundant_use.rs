use indoc::indoc;
use mago_linter::integration::Integration;
use mago_linter::integration::IntegrationSet;
use mago_linter::rule::NoRedundantUseRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = used_import_is_not_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace App;

            use App\Helpers\ArrayHelper;

            $result = ArrayHelper::combine([]);
        "}
    }

    test_lint_success! {
        name = used_import_with_leading_backslash_is_not_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace Example;

            use \DOMDocument;

            $_ = new DOMDocument();
        "}
    }

    test_lint_success! {
        name = multiple_used_imports_with_leading_backslash,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace Example;

            use \DOMDocument;
            use \DOMElement;

            $doc = new DOMDocument();
            $elem = new DOMElement('div');
        "}
    }

    test_lint_success! {
        name = function_import_with_leading_backslash_is_not_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace Example;

            use function \array_map;

            $_ = array_map(fn($x) => $x, []);
        "}
    }

    test_lint_success! {
        name = const_import_with_leading_backslash_is_not_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace Example;

            use const \PHP_VERSION;

            $_ = PHP_VERSION;
        "}
    }

    test_lint_success! {
        name = tempest_inline_usage,
        rule = NoRedundantUseRule,
        filename = "test.view.php",
        settings = |settings: &mut Settings| {
            settings.integrations = IntegrationSet::only(Integration::Tempest);
        },
        code = indoc! {r#"
            <?php

            use Tests\Tempest\Fixtures\Modules\Home\HomeController;
            use function Tempest\Router\uri;

            ?>

            {{ uri(HomeController::class) }}
        "#}
    }

    test_lint_failure! {
        name = unused_import_is_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace App;

            use App\Helpers\StringHelper;

            $result = [];
        "}
    }

    test_lint_failure! {
        name = unused_import_with_leading_backslash_is_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace Example;

            use \DOMDocument;

            $_ = 'no usage';
        "}
    }

    test_lint_failure! {
        name = unused_function_import_with_leading_backslash_is_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace Example;

            use function \array_map;

            $_ = [];
        "}
    }

    test_lint_failure! {
        name = unused_const_import_with_leading_backslash_is_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace Example;

            use const \PHP_VERSION;

            $_ = 1;
        "}
    }

    test_lint_failure! {
        name = partially_unused_imports,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace App;

            use App\Helpers\ArrayHelper;
            use App\Helpers\StringHelper;

            $result = ArrayHelper::combine([]);
        "}
    }

    test_lint_success! {
        name = different_namespace_import_is_not_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace Foo\Bar;

            use Foo\Baz\Qux;

            $_ = new Qux();
        "}
    }

    test_lint_success! {
        name = root_import_in_namespace_is_not_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace App;

            use RuntimeException;

            throw new RuntimeException('error');
        "}
    }

    test_lint_success! {
        name = parent_namespace_import_is_not_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace Foo\Bar\Baz;

            use Foo\Bar\Qux;

            $_ = new Qux();
        "}
    }

    test_lint_success! {
        name = same_namespace_import_with_alias_is_not_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace Foo\Bar;

            use Foo\Bar\Baz as Qux;

            $_ = new Qux();
        "}
    }

    test_lint_failure! {
        name = same_namespace_import_is_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace Foo\Bar;

            use Foo\Bar\Baz;

            $_ = new Baz();
        "}
    }

    test_lint_failure! {
        name = same_namespace_function_import_is_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace Foo\Bar;

            use function Foo\Bar\qux;

            qux();
        "}
    }

    test_lint_failure! {
        name = same_namespace_const_import_is_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace Foo\Bar;

            use const Foo\Bar\QUXX;

            echo QUXX;
        "}
    }

    test_lint_failure! {
        name = root_namespace_class_import_is_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            use Foo;

            $_ = new Foo();
        "}
    }

    test_lint_failure! {
        name = root_namespace_function_import_is_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            use function strlen;

            echo strlen('hello');
        "}
    }

    test_lint_failure! {
        name = root_namespace_const_import_is_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            use const PHP_VERSION;

            echo PHP_VERSION;
        "}
    }

    test_lint_failure! {
        name = braced_root_namespace_import_is_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace {
                use RuntimeException;

                throw new RuntimeException('error');
            }
        "}
    }

    test_lint_failure! {
        name = braced_root_namespace_function_import_is_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace {
                use function strlen;

                echo strlen('a');
            }
        "}
    }

    test_lint_failure! {
        name = braced_root_namespace_const_import_is_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace {
                use const PHP_VERSION_ID;

                echo PHP_VERSION_ID;
            }
        "}
    }

    test_lint_failure! {
        name = same_namespace_import_case_insensitive,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace foo\bar;

            use Foo\Bar\Baz;

            $_ = new Baz();
        "}
    }

    test_lint_failure! {
        name = same_namespace_import_with_same_name_alias_is_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace Foo\Bar;

            use Foo\Bar\Baz as Baz;

            $_ = new Baz();
        "}
    }

    test_lint_failure! {
        name = root_namespace_import_with_same_name_alias_is_redundant,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            use Foo as Foo;

            $_ = new Foo();
        "}
    }

    test_lint_failure! {
        name = import_not_used_despite_substring_in_docblock,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace App\Commands;

            use Config;

            class TestCommand
            {
                public function handle(): void
                {
                    /**
                     * @var Collection<int, ConfigUsage> $usages
                     */
                    $usages = new Collection();
                }
            }
        "}
    }

    test_lint_success! {
        name = import_used_in_docblock_as_whole_word,
        rule = NoRedundantUseRule,
        code = indoc! {r"
            <?php

            namespace App\Commands;

            use Config;

            class TestCommand
            {
                public function handle(): void
                {
                    /**
                     * @var Config $config
                     */
                    $config = null;
                }
            }
        "}
    }
