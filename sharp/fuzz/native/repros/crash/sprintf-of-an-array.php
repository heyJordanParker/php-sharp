<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        echo @sprintf('%s', self::same([1])), "\n";
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
