<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        $number = self::same(5);
        try {
            self::adds($number);
        } catch (\TypeError $error) {
            echo "refused\n";
        }
        var_dump($number);
    }

    private static function adds(iterable &$values): void
    {
        echo "entered\n";
        $values = [1];
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
