<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        $found = self::same(false);
        try {
            var_dump(@$found[1]);
        } catch (\Error $error) {
            echo $error->getMessage(), "\n";
        }
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
