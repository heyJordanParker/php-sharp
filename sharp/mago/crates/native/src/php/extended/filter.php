<?php

abstract class SharpFilterIterator implements Iterator
{
    private $sharpHeld = null;

    public function __construct(mixed $iterator)
    {
        $this->sharpHeld = new \IteratorIterator($iterator);
    }

    abstract public function accept(): bool;

    public function rewind(): void
    {
        $this->sharpHeld->rewind();
        $this->sharpSkip();
    }

    public function next(): void
    {
        $this->sharpHeld->next();
        $this->sharpSkip();
    }

    public function valid(): bool
    {
        return $this->sharpHeld->valid();
    }

    public function current(): mixed
    {
        return $this->sharpHeld->current();
    }

    public function key(): mixed
    {
        return $this->sharpHeld->key();
    }

    public function getInnerIterator(): mixed
    {
        return $this->sharpHeld->getInnerIterator();
    }

    private function sharpSkip(): void
    {
        while ($this->sharpHeld->valid() && !$this->accept()) {
            $this->sharpHeld->next();
        }
    }
}
