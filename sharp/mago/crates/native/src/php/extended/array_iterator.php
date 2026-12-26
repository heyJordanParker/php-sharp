<?php

class SharpArrayIterator implements Iterator, ArrayAccess, Countable
{
    private $sharpHeld = null;

    public function __construct($array = [])
    {
        $this->sharpHeld = new \ArrayIterator($array);
    }

    private function sharpHeld()
    {
        if ($this->sharpHeld === null) {
            $this->sharpHeld = new \ArrayIterator();
        }

        return $this->sharpHeld;
    }

    public function offsetExists(mixed $key): bool
    {
        return $this->sharpHeld()->offsetExists($key);
    }

    public function offsetGet(mixed $key): mixed
    {
        return $this->sharpHeld()->offsetGet($key);
    }

    public function offsetSet(mixed $key, mixed $value): void
    {
        $this->sharpHeld()->offsetSet($key, $value);
    }

    public function offsetUnset(mixed $key): void
    {
        $this->sharpHeld()->offsetUnset($key);
    }

    public function append(mixed $value): void
    {
        $this->offsetSet(null, $value);
    }

    public function count(): int
    {
        return $this->sharpHeld()->count();
    }

    public function getArrayCopy(): array
    {
        return $this->sharpHeld()->getArrayCopy();
    }

    public function current(): mixed
    {
        return $this->sharpHeld()->current();
    }

    public function key(): mixed
    {
        return $this->sharpHeld()->key();
    }

    public function next(): void
    {
        $this->sharpHeld()->next();
    }

    public function rewind(): void
    {
        $this->sharpHeld()->rewind();
    }

    public function valid(): bool
    {
        return $this->sharpHeld()->valid();
    }
}

class SharpRecursiveArrayIterator extends SharpArrayIterator implements RecursiveIterator
{
    public function hasChildren(): bool
    {
        $current = $this->current();

        return is_array($current) || is_object($current);
    }

    public function getChildren(): mixed
    {
        return new static($this->current());
    }
}
