<?php

declare(strict_types=1);

namespace PHPUnit\Framework;

abstract class TestCase
{
    /**
     * @template T of object
     *
     * @param class-string<T> $class
     *
     * @return T
     */
    public function createMock(string $class): object
    {
        return new $class();
    }
}
