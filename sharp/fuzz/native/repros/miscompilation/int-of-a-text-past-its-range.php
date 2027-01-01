<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        var_dump((int) self::same('9999999999999999999'), (int) self::same('-9999999999999999999'));
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
