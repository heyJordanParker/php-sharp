<?php

class SharpSplDoublyLinkedList implements Iterator, Countable, ArrayAccess
{
    private $sharpHeld = null;

    protected function sharpList()
    {
        return new \SplDoublyLinkedList();
    }

    private function sharpHeld()
    {
        if ($this->sharpHeld === null) {
            $this->sharpHeld = $this->sharpList();
        }

        return $this->sharpHeld;
    }

    public function push(mixed $value): void
    {
        $this->sharpHeld()->push($value);
    }

    public function pop(): mixed
    {
        return $this->sharpHeld()->pop();
    }

    public function unshift(mixed $value): void
    {
        $this->sharpHeld()->unshift($value);
    }

    public function shift(): mixed
    {
        return $this->sharpHeld()->shift();
    }

    public function top(): mixed
    {
        return $this->sharpHeld()->top();
    }

    public function bottom(): mixed
    {
        return $this->sharpHeld()->bottom();
    }

    public function add(int $index, mixed $value): void
    {
        $this->sharpHeld()->add($index, $value);
    }

    public function count(): int
    {
        return $this->sharpHeld()->count();
    }

    public function isEmpty(): bool
    {
        return $this->sharpHeld()->isEmpty();
    }

    public function offsetExists($index): bool
    {
        return $this->sharpHeld()->offsetExists($index);
    }

    public function offsetGet($index): mixed
    {
        return $this->sharpHeld()->offsetGet($index);
    }

    public function offsetSet($index, mixed $value): void
    {
        $this->sharpHeld()->offsetSet($index, $value);
    }

    public function offsetUnset($index): void
    {
        $this->sharpHeld()->offsetUnset($index);
    }

    public function rewind(): void
    {
        $this->sharpHeld()->rewind();
    }

    public function next(): void
    {
        $this->sharpHeld()->next();
    }

    public function prev(): void
    {
        $this->sharpHeld()->prev();
    }

    public function valid(): bool
    {
        return $this->sharpHeld()->valid();
    }

    public function current(): mixed
    {
        return $this->sharpHeld()->current();
    }

    public function key(): mixed
    {
        return $this->sharpHeld()->key();
    }

    public function setIteratorMode(int $mode): int
    {
        return $this->sharpHeld()->setIteratorMode($mode);
    }

    public function getIteratorMode(): int
    {
        return $this->sharpHeld()->getIteratorMode();
    }
}

class SharpSplStack extends SharpSplDoublyLinkedList
{
    protected function sharpList()
    {
        return new \SplStack();
    }
}

class SharpSplQueue extends SharpSplDoublyLinkedList
{
    protected function sharpList()
    {
        return new \SplQueue();
    }

    public function enqueue(mixed $value): void
    {
        $this->push($value);
    }

    public function dequeue(): mixed
    {
        return $this->shift();
    }
}
