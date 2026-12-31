<?php

// The mocks of a package whose tests mock nothing.

namespace Harness;

final class Mocks
{
    public static function make(string $class): object
    {
        throw new \LogicException('no mock of ' . $class);
    }
}
