<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        var_dump(self::same('<') <= self::same(NAN));
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
