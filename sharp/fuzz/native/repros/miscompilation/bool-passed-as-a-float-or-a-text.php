<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        try {
            var_dump(self::real(self::same(true)), self::text(self::same(true)));
        } catch (\TypeError $error) {
            echo "refused\n";
        }
    }

    private static function real(float $number): float
    {
        return $number;
    }

    private static function text(string $text): string
    {
        return $text;
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
