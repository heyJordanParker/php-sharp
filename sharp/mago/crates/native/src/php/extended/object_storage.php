<?php

class SharpSplObjectStorage implements Countable, Iterator, ArrayAccess
{
    private $sharpHeld = null;

    private function sharpHeld()
    {
        if ($this->sharpHeld === null) {
            $this->sharpHeld = new \SplObjectStorage();
        }

        return $this->sharpHeld;
    }

    public function offsetExists($object): bool
    {
        return $this->sharpHeld()->offsetExists($object);
    }

    public function offsetGet($object): mixed
    {
        return $this->sharpHeld()->offsetGet($object);
    }

    public function offsetSet($object, mixed $info = null): void
    {
        $this->sharpHeld()->offsetSet($object, $info);
    }

    public function offsetUnset($object): void
    {
        $this->sharpHeld()->offsetUnset($object);
    }

    public function attach(object $object, mixed $info = null): void
    {
        $this->sharpHeld()->offsetSet($object, $info);
    }

    public function contains(object $object): bool
    {
        return $this->sharpHeld()->offsetExists($object);
    }

    public function detach(object $object): void
    {
        $this->sharpHeld()->offsetUnset($object);
    }

    public function count(): int
    {
        return $this->sharpHeld()->count();
    }

    public function rewind(): void
    {
        $this->sharpHeld()->rewind();
    }

    public function valid(): bool
    {
        return $this->sharpHeld()->valid();
    }

    public function current(): object
    {
        return $this->sharpHeld()->current();
    }

    public function key(): int
    {
        return $this->sharpHeld()->key();
    }

    public function next(): void
    {
        $this->sharpHeld()->next();
    }

    public function getInfo(): mixed
    {
        return $this->sharpHeld()->getInfo();
    }

    public function setInfo(mixed $info): void
    {
        $this->sharpHeld()->setInfo($info);
    }
}
