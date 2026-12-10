use indoc::indoc;
use mago_linter::integration::Integration;
use mago_linter::rule::NoServiceStateMutationRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    fn symfony_settings(s: &mut Settings) {
        s.integrations.insert(Integration::Symfony);
    }

    test_lint_success! {
        name = assignment_in_constructor_is_allowed,
        rule = NoServiceStateMutationRule,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class OrderService
            {
                public function __construct()
                {
                    $this->items = [];
                }
            }
        "#},
    }

    test_lint_success! {
        name = assignment_in_reset_method_is_allowed,
        rule = NoServiceStateMutationRule,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class OrderService
            {
                public function reset(): void
                {
                    $this->items = [];
                }
            }
        "#},
    }

    test_lint_success! {
        name = excluded_namespace_entity,
        rule = NoServiceStateMutationRule,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Entity;

            class Order
            {
                public function setTotal(int $total): void
                {
                    $this->total = $total;
                }
            }
        "#},
    }

    test_lint_success! {
        name = excluded_namespace_dto,
        rule = NoServiceStateMutationRule,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\DTO;

            class OrderData
            {
                public function setTotal(int $total): void
                {
                    $this->total = $total;
                }
            }
        "#},
    }

    test_lint_success! {
        name = outside_included_namespace,
        rule = NoServiceStateMutationRule,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace Vendor\Library;

            class SomeClass
            {
                public function doSomething(): void
                {
                    $this->count = 0;
                }
            }
        "#},
    }

    test_lint_success! {
        name = local_variable_assignment_is_fine,
        rule = NoServiceStateMutationRule,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class OrderService
            {
                public function process(): void
                {
                    $count = 0;
                }
            }
        "#},
    }

    test_lint_success! {
        name = reading_property_is_fine,
        rule = NoServiceStateMutationRule,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class OrderService
            {
                public function findAll(): array
                {
                    return $this->repository->findAll();
                }
            }
        "#},
    }

    test_lint_success! {
        name = no_namespace_is_skipped,
        rule = NoServiceStateMutationRule,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            class OrderService
            {
                public function process(): void
                {
                    $this->count = 0;
                }
            }
        "#},
    }

    test_lint_failure! {
        name = mutation_in_nested_class_reported_once,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class OuterService
            {
                public function run(): void
                {
                    class InnerService
                    {
                        private string $x = '';

                        public function doSomething(): void
                        {
                            $this->x .= 'a';
                        }
                    }
                }
            }
        "#},
    }

    test_lint_failure! {
        name = direct_assignment_in_method,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class OrderService
            {
                public function process(int $orderId): void
                {
                    $this->lastOrderId = $orderId;
                }
            }
        "#},
    }

    test_lint_failure! {
        name = compound_assignment_in_method,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class LogService
            {
                public function append(string $message): void
                {
                    $this->log .= $message;
                }
            }
        "#},
    }

    test_lint_failure! {
        name = post_increment_in_method,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class CounterService
            {
                public function increment(): void
                {
                    $this->count++;
                }
            }
        "#},
    }

    test_lint_failure! {
        name = pre_decrement_in_method,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class CounterService
            {
                public function decrement(): void
                {
                    --$this->count;
                }
            }
        "#},
    }

    test_lint_failure! {
        name = array_push_in_method,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class CollectorService
            {
                public function collect(mixed $item): void
                {
                    $this->items[] = $item;
                }
            }
        "#},
    }

    test_lint_failure! {
        name = unset_in_method,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class CacheService
            {
                public function remove(string $key): void
                {
                    unset($this->data[$key]);
                }
            }
        "#},
    }

    test_lint_failure! {
        name = multiple_mutations_in_method,
        rule = NoServiceStateMutationRule,
        count = 2,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class OrderService
            {
                public function process(int $orderId): void
                {
                    $this->lastOrderId = $orderId;
                    $this->count++;
                }
            }
        "#},
    }

    test_lint_failure! {
        name = array_key_assignment_in_method,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class RegistryService
            {
                public function register(string $key, mixed $value): void
                {
                    $this->items[$key] = $value;
                }
            }
        "#},
    }

    test_lint_failure! {
        name = addition_assignment_in_method,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class TotalService
            {
                public function add(float $amount): void
                {
                    $this->total += $amount;
                }
            }
        "#},
    }

    test_lint_failure! {
        name = multiple_unset_targets,
        rule = NoServiceStateMutationRule,
        count = 2,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class CacheService
            {
                public function clear(): void
                {
                    unset($this->a, $this->b);
                }
            }
        "#},
    }

    test_lint_failure! {
        name = static_property_post_increment_self,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class CounterService
            {
                private static int $counter = 0;

                public static function increment(): void
                {
                    self::$counter++;
                }
            }
        "#},
    }

    test_lint_failure! {
        name = static_property_assignment_via_static,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class CounterService
            {
                private static int $counter = 0;

                public static function setCounter(int $value): void
                {
                    static::$counter = $value;
                }
            }
        "#},
    }

    test_lint_success! {
        name = class_implementing_reset_interface_is_skipped,
        rule = NoServiceStateMutationRule,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            use Symfony\Contracts\Service\ResetInterface;

            class CacheService implements ResetInterface
            {
                public function warmUp(): void
                {
                    $this->data = [];
                }

                public function reset(): void
                {
                    $this->data = null;
                }
            }
        "#},
    }

    test_lint_failure! {
        name = static_property_compound_assignment,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class LogService
            {
                private static string $log = '';

                public static function append(string $msg): void
                {
                    self::$log .= $msg;
                }
            }
        "#},
    }

    test_lint_failure! {
        name = mutation_in_trait_method,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            trait CounterTrait
            {
                public function increment(): void
                {
                    $this->count++;
                }
            }
        "#},
    }

    test_lint_success! {
        name = trait_constructor_is_allowed,
        rule = NoServiceStateMutationRule,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            trait Initializable
            {
                public function __construct()
                {
                    $this->items = [];
                }
            }
        "#},
    }

    test_lint_failure! {
        name = mutation_in_return_expression,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class CounterService
            {
                private int $counter = 0;

                public function getAndIncrement(): int
                {
                    return ++$this->counter;
                }
            }
        "#},
    }

    test_lint_failure! {
        name = mutation_via_null_coalescing_assignment,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class CacheService
            {
                private ?int $value = null;

                public function getOrSet(int $default): int
                {
                    return $this->value ??= $default;
                }
            }
        "#},
    }

    test_lint_failure! {
        name = mutation_in_nested_array_key,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class RegistryService
            {
                private array $data = [];

                public function set(string $group, string $key, mixed $value): void
                {
                    $this->data[$group][$key] = $value;
                }
            }
        "#},
    }

    test_lint_failure! {
        name = static_mutation_in_return,
        rule = NoServiceStateMutationRule,
        count = 1,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class IdService
            {
                private static int $nextId = 0;

                public static function next(): int
                {
                    return ++self::$nextId;
                }
            }
        "#},
    }

    test_lint_success! {
        name = property_reads_in_array_literal_are_not_mutations,
        rule = NoServiceStateMutationRule,
        settings = symfony_settings,
        code = indoc! {r#"
            <?php

            namespace App\Service;

            class OrderService
            {
                public function toArray(): array
                {
                    return [
                        'id' => $this->id,
                        'name' => $this->name,
                    ];
                }
            }
        "#},
    }
