<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        var_dump(self::same('1e1000') == '1e1001');
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
