<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        $flag = self::same(true);
        $flag++;
        $none = self::same(null);
        $none--;
        var_dump($flag, $none);
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
