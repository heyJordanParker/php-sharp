<?php

function stored_double(int $n): int
{
    return $n * 2;
}

class StoredCounter
{
    public function __construct(public int $n = 0) {}

    public function next(): int
    {
        return ++$this->n;
    }
}

return __FILE__;
