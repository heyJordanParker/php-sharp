<?php

// What PHP gives each enum, for a call that finds the enum or the method by its name. A call that names both runs the
// compiler's own.

trait SharpCases
{
    public static function cases(): array
    {
        return self::cases();
    }
}

trait SharpBackedCases
{
    public static function cases(): array
    {
        return self::cases();
    }

    public static function from(int|string $value): static
    {
        return self::from($value);
    }

    public static function tryFrom(int|string $value): ?static
    {
        return self::tryFrom($value);
    }
}
