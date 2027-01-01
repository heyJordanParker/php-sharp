<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        try {
            array_combine(['a', 'b'], self::same([1]));
        } catch (\Throwable $error) {
            echo $error::class, "\n";
        }
        try {
            array_fill(0, self::same(-1), 0);
        } catch (\Throwable $error) {
            echo $error::class, "\n";
        }
        try {
            str_repeat('a', self::same(-1));
        } catch (\Throwable $error) {
            echo $error::class, "\n";
        }
        try {
            explode(self::same(''), 'abc');
        } catch (\Throwable $error) {
            echo $error::class, "\n";
        }
        try {
            max(self::same([]));
        } catch (\Throwable $error) {
            echo $error::class, "\n";
        }
        try {
            sprintf(self::same('%d'));
        } catch (\Throwable $error) {
            echo $error::class, "\n";
        }
        try {
            strpos('abc', 'b', self::same(10));
        } catch (\Throwable $error) {
            echo $error::class, "\n";
        }
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
