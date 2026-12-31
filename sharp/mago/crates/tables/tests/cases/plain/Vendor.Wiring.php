<?php
namespace Vendor;

final class Wiring
{
    public static function bell(): \App\Wired\Bell
    {
        return new \App\Wired\Bell();
    }
}
