<?php

class SharpSplPriorityQueue implements Iterator, Countable
{
    public const int EXTR_DATA = 1;
    public const int EXTR_PRIORITY = 2;
    public const int EXTR_BOTH = 3;

    private $sharpHeld = null;

    private function sharpHeld()
    {
        if ($this->sharpHeld === null) {
            $this->sharpHeld = new \SplPriorityQueue();
        }

        return $this->sharpHeld;
    }

    private function sharpBy()
    {
        return fn(mixed $one, mixed $other) => $this->compare($one, $other);
    }

    public function compare(mixed $priority1, mixed $priority2): int
    {
        return $priority1 < $priority2 ? -1 : ($priority1 > $priority2 ? 1 : 0);
    }

    public function insert(mixed $value, mixed $priority): bool
    {
        return $this->sharpHeld()->insert($value, $priority, $this->sharpBy());
    }

    public function extract(): mixed
    {
        return $this->sharpHeld()->extract($this->sharpBy());
    }

    public function next(): void
    {
        $this->sharpHeld()->next($this->sharpBy());
    }

    public function setExtractFlags(int $flags): int
    {
        return $this->sharpHeld()->setExtractFlags($flags);
    }

    public function getExtractFlags(): int
    {
        return $this->sharpHeld()->getExtractFlags();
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
