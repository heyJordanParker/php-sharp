<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        $text = self::same('abc');
        var_dump(isset($text['01']), $text['1x'] ?? 'none');
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
