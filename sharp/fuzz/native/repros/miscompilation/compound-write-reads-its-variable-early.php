<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        $number = self::same(1);
        $number += ++$number;
        $text = self::same('a');
        $text .= $text = 'b';
        var_dump($number, $text);
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
