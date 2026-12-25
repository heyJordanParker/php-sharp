<?php

class SharpSplObjectStorage implements Countable, Iterator, ArrayAccess
{
    private $held = null;

    private function held()
    {
        if ($this->held === null) {
            $this->held = new \SplObjectStorage();
        }

        return $this->held;
    }

    public function offsetExists($object): bool
    {
        return $this->held()->offsetExists($object);
    }

    public function offsetGet($object): mixed
    {
        return $this->held()->offsetGet($object);
    }

    public function offsetSet($object, mixed $info = null): void
    {
        $this->held()->offsetSet($object, $info);
    }

    public function offsetUnset($object): void
    {
        $this->held()->offsetUnset($object);
    }

    public function attach(object $object, mixed $info = null): void
    {
        $this->held()->offsetSet($object, $info);
    }

    public function contains(object $object): bool
    {
        return $this->held()->offsetExists($object);
    }

    public function detach(object $object): void
    {
        $this->held()->offsetUnset($object);
    }

    public function count(): int
    {
        return $this->held()->count();
    }

    public function rewind(): void
    {
        $this->held()->rewind();
    }

    public function valid(): bool
    {
        return $this->held()->valid();
    }

    public function current(): object
    {
        return $this->held()->current();
    }

    public function key(): int
    {
        return $this->held()->key();
    }

    public function next(): void
    {
        $this->held()->next();
    }

    public function getInfo(): mixed
    {
        return $this->held()->getInfo();
    }

    public function setInfo(mixed $info): void
    {
        $this->held()->setInfo($info);
    }
}
