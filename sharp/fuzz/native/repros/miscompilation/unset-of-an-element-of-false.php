<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        $found = self::same(false);
        try {
            unset($found[1]);
            var_dump($found);
        } catch (\Error $error) {
            echo $error->getMessage(), "\n";
        }
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
