<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        $list = self::same([1]);
        $same =& $list;
        $list[] = $same;
        echo gettype($list[1]), "\n";
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
