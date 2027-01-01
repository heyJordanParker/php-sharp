<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        try {
            $list = [PHP_INT_MAX => 1];
            $list[] = 2;
            echo count($list), "\n";
        } catch (\Throwable $error) {
            echo $error::class, "\n";
        }
        try {
            $list = [PHP_INT_MAX => 1, 2];
            var_dump($list);
        } catch (\Throwable $error) {
            echo $error::class, "\n";
        }
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
