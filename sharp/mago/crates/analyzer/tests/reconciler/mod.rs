use mago_analyzer::settings::Settings;

use crate::test_analysis;

test_analysis! {
    name = isset_narrows_a_path_of_members_indexes_and_static_properties,
    settings = Settings { allow_possibly_undefined_array_keys: false, ..Default::default() },
    code = "<?php
        final class Item {
            public ?int $count = null;
        }

        final class Box {
            /** @var array<int, Item> */
            public array $items = [];
        }

        final class Registry {
            /** @var array<string, array<string, int>> */
            public static array $entries = [];
        }

        function item_count(Box $box): int {
            if (isset($box->items[0]->count)) {
                return $box->items[0]->count;
            }

            return 0;
        }

        function entry(): int {
            if (isset(Registry::$entries['a']['b'])) {
                return Registry::$entries['a']['b'];
            }

            return 0;
        }
    "
}
