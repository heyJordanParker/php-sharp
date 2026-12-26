<?php

class SharpArrayObject implements IteratorAggregate, ArrayAccess, Countable
{
    private $sharpHeld = null;

    public function __construct($array = [])
    {
        $this->sharpHeld = new \ArrayObject($array);
    }

    private function sharpHeld()
    {
        if ($this->sharpHeld === null) {
            $this->sharpHeld = new \ArrayObject();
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

    public function exchangeArray($array): array
    {
        return $this->sharpHeld()->exchangeArray($array);
    }

    public function getIterator()
    {
        return $this->sharpHeld()->getIterator();
    }
}
