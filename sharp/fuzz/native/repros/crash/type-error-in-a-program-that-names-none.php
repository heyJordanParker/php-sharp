<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        try {
            echo self::same('z') + 1;
        } catch (\Throwable $error) {
            echo $error::class, "\n";
        }
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
