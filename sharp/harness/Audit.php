<?php

// A plain PHP audit log, whose methods the spec declares with the effect Database (section 6.1).
final class Audit
{
    public static function record(string $what): void
    {
    }

    public static function count(): int
    {
        return 0;
    }
}
