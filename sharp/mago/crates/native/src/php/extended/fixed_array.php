<?php

class SharpSplFixedArray implements IteratorAggregate, ArrayAccess, Countable
{
    private $sharpHeld = null;

    public function __construct(int $size = 0)
    {
        $this->sharpHeld = new \SplFixedArray($size);
    }

    private function sharpHeld()
    {
        if ($this->sharpHeld === null) {
            $this->sharpHeld = new \SplFixedArray();
        }

        return $this->sharpHeld;
    }

    public function offsetExists(mixed $index): bool
    {
        return $this->sharpHeld()->offsetExists($index);
    }

    public function offsetGet(mixed $index): mixed
    {
        return $this->sharpHeld()->offsetGet($index);
    }

    public function offsetSet(mixed $index, mixed $value): void
    {
        $this->sharpHeld()->offsetSet($index, $value);
    }

    public function offsetUnset(mixed $index): void
    {
        $this->sharpHeld()->offsetUnset($index);
    }

    public function count(): int
    {
        return $this->sharpHeld()->count();
    }

    public function getSize(): int
    {
        return $this->sharpHeld()->getSize();
    }

    public function setSize(int $size): bool
    {
        return $this->sharpHeld()->setSize($size);
    }

    public function toArray(): array
    {
        return $this->sharpHeld()->toArray();
    }

    public function getIterator(): Iterator
    {
        return $this->sharpHeld()->getIterator();
    }
}
