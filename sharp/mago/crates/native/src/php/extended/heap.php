<?php

abstract class SharpSplHeap implements Iterator, Countable
{
    private $sharpHeld = null;

    protected function sharpHeap()
    {
        return new \SplMaxHeap();
    }

    private function sharpHeld()
    {
        if ($this->sharpHeld === null) {
            $this->sharpHeld = $this->sharpHeap();
        }

        return $this->sharpHeld;
    }

    private function sharpBy()
    {
        return fn(mixed $one, mixed $other) => $this->compare($one, $other);
    }

    abstract protected function compare(mixed $value1, mixed $value2): int;

    public function insert(mixed $value): bool
    {
        return $this->sharpHeld()->insert($value, $this->sharpBy());
    }

    public function extract(): mixed
    {
        return $this->sharpHeld()->extract($this->sharpBy());
    }

    public function next(): void
    {
        $this->sharpHeld()->next($this->sharpBy());
    }

    public function top(): mixed
    {
        return $this->sharpHeld()->top();
    }

    public function count(): int
    {
        return $this->sharpHeld()->count();
    }

    public function isEmpty(): bool
    {
        return $this->sharpHeld()->isEmpty();
    }

    public function current(): mixed
    {
        return $this->sharpHeld()->current();
    }

    public function key(): int
    {
        return $this->sharpHeld()->key();
    }

    public function valid(): bool
    {
        return $this->sharpHeld()->valid();
    }

    public function recoverFromCorruption(): bool
    {
        return $this->sharpHeld()->recoverFromCorruption();
    }

    public function isCorrupted(): bool
    {
        return $this->sharpHeld()->isCorrupted();
    }

    public function rewind(): void
    {
    }
}

class SharpSplMinHeap extends SharpSplHeap
{
    protected function compare(mixed $value1, mixed $value2): int
    {
        return $value2 < $value1 ? -1 : ($value2 > $value1 ? 1 : 0);
    }
}

class SharpSplMaxHeap extends SharpSplHeap
{
    protected function compare(mixed $value1, mixed $value2): int
    {
        return $value1 < $value2 ? -1 : ($value1 > $value2 ? 1 : 0);
    }
}
