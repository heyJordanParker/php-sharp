<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        var_dump(intval(self::same('0b11'), 0), intval(self::same('012'), 0), intval(self::same('z'), 36), intval(self::same('0x1A'), 16));
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
