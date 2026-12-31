<?php
namespace Vendor;

final class Falls
{
    /** @return string|false */
    public static function text() { return "a"; }

    /** @return int|false */
    public static function number() { return 1; }

    /** @return array<int, string>|false */
    public static function all() { return []; }

    /** @return array<int, string> */
    public static function names() { return []; }

    /** @return mixed */
    public static function anything() { return 1; }

    /** @return never */
    public static function stop() { exit(1); }
}
