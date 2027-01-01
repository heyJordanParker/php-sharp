<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        $text = self::same('12abc');
        $text['1'] = 9;
        $text[2] = 9.5;
        $text[-9] = 'z';
        echo $text, "\n";
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
