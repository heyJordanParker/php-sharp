<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        try {
            var_dump(self::whole(self::same(-2.5)), self::whole(self::same('5.5')));
        } catch (\TypeError $error) {
            echo "refused\n";
        }
    }

    private static function whole(int $number): int
    {
        return $number;
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
