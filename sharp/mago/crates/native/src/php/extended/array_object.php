<?php

class SharpArrayObject implements IteratorAggregate, ArrayAccess, Countable
{
    private $held = null;

    public function __construct($array = [])
    {
        $this->held = new \ArrayObject($array);
    }

    private function held()
    {
        if ($this->held === null) {
            $this->held = new \ArrayObject();
        }

        return $this->held;
    }

    public function offsetExists(mixed $key): bool
    {
        return $this->held()->offsetExists($key);
    }

    public function offsetGet(mixed $key): mixed
    {
        return $this->held()->offsetGet($key);
    }

    public function offsetSet(mixed $key, mixed $value): void
    {
        $this->held()->offsetSet($key, $value);
    }

    public function offsetUnset(mixed $key): void
    {
        $this->held()->offsetUnset($key);
    }

    public function append(mixed $value): void
    {
        $this->offsetSet(null, $value);
    }

    public function count(): int
    {
        return $this->held()->count();
    }

    public function getArrayCopy(): array
    {
        return $this->held()->getArrayCopy();
    }

    public function exchangeArray($array): array
    {
        return $this->held()->exchangeArray($array);
    }

    public function getIterator()
    {
        return $this->held()->getIterator();
    }
}
