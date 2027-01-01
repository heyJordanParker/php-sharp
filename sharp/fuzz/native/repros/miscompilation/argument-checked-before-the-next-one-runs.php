<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        try {
            self::takes(self::same('a'), self::says());
        } catch (\TypeError $error) {
            echo "refused\n";
        }
    }

    private static function takes(array $list, mixed $other): void
    {
    }

    private static function says(): int
    {
        echo "runs\n";

        return 1;
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
