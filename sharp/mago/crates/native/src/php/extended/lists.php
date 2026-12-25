<?php

class SharpSplDoublyLinkedList implements Iterator, Countable, ArrayAccess
{
    private $held = null;

    protected function sharpList()
    {
        return new \SplDoublyLinkedList();
    }

    private function held()
    {
        if ($this->held === null) {
            $this->held = $this->sharpList();
        }

        return $this->held;
    }

    public function push(mixed $value): void
    {
        $this->held()->push($value);
    }

    public function pop(): mixed
    {
        return $this->held()->pop();
    }

    public function unshift(mixed $value): void
    {
        $this->held()->unshift($value);
    }

    public function shift(): mixed
    {
        return $this->held()->shift();
    }

    public function top(): mixed
    {
        return $this->held()->top();
    }

    public function bottom(): mixed
    {
        return $this->held()->bottom();
    }

    public function add(int $index, mixed $value): void
    {
        $this->held()->add($index, $value);
    }

    public function count(): int
    {
        return $this->held()->count();
    }

    public function isEmpty(): bool
    {
        return $this->held()->isEmpty();
    }

    public function offsetExists($index): bool
    {
        return $this->held()->offsetExists($index);
    }

    public function offsetGet($index): mixed
    {
        return $this->held()->offsetGet($index);
    }

    public function offsetSet($index, mixed $value): void
    {
        $this->held()->offsetSet($index, $value);
    }

    public function offsetUnset($index): void
    {
        $this->held()->offsetUnset($index);
    }

    public function rewind(): void
    {
        $this->held()->rewind();
    }

    public function next(): void
    {
        $this->held()->next();
    }

    public function prev(): void
    {
        $this->held()->prev();
    }

    public function valid(): bool
    {
        return $this->held()->valid();
    }

    public function current(): mixed
    {
        return $this->held()->current();
    }

    public function key(): mixed
    {
        return $this->held()->key();
    }

    public function setIteratorMode(int $mode): int
    {
        return $this->held()->setIteratorMode($mode);
    }

    public function getIteratorMode(): int
    {
        return $this->held()->getIteratorMode();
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
