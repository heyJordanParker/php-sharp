<?php
namespace Acme;

final class Tool
{
    public static function run(string $text): mixed
    {
        try {
            return eval($text);
        } catch (\TypeError | \ArithmeticError | \ValueError $e) {
            return $e->getMessage();
        } catch (\Error $e) {
            return get_class($e);
        }
    }
}
