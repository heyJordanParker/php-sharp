<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        $number = self::same(5);
        try {
            var_dump(@$number[1]);
        } catch (\Error $error) {
            echo $error->getMessage(), "\n";
        }
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
