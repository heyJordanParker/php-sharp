<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        [$first, $second] = self::same(5);
        var_dump($first, $second);
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
