<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        echo ucwords(self::same('a-b c'), '-'), "\n";
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
