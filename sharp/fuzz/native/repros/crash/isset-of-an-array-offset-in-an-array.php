<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        try {
            $list = self::same([1, 2]);
            var_dump(isset($list[self::same([1])]));
        } catch (\Throwable $error) {
            echo $error::class, "\n";
        }
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
