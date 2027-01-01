<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        var_dump((int) self::same(1e100), (int) self::same(INF), (int) self::same(9.3e18), 1 | self::same(1e100));
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
