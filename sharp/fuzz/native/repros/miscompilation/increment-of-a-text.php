<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        try {
            $word = self::same('Az');
            $word++;
            $empty = self::same('');
            $empty--;
            var_dump($word, $empty);
        } catch (\TypeError $error) {
            echo $error->getMessage(), "\n";
        }
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
