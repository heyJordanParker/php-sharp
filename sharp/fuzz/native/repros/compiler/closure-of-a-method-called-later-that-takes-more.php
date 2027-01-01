<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        echo json_encode(self::doubled(self::same([1, 2]))), "\n";
    }

    private static function doubled(array $list): array
    {
        return self::raised(array_map(fn (int $one): int => $one * 2, $list), 100);
    }

    private static function raised(array $list, int $by): array
    {
        return array_map(fn (int $one): int => $one + $by, $list);
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
