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
        return self::raised(array_map(fn (int $one): int => $one * 2, $list));
    }

    private static function raised(array $list): array
    {
        return array_map(fn (int $one): int => $one + 100, $list);
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
