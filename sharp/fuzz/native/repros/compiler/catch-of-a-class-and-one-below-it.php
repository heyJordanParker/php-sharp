<?php

namespace App;

class Plain
{
    public static function run(): void
    {
        try {
            echo intdiv(1, (int) self::same(0));
        } catch (\DivisionByZeroError | \ArithmeticError $error) {
            echo $error::class, "\n";
        }
    }

    private static function same(mixed $value): mixed
    {
        return $value;
    }
}
