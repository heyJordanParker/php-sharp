<?php

class MultipleIterator implements Iterator
{
    public const MIT_NEED_ANY = 0;
    public const MIT_NEED_ALL = 1;
    public const MIT_KEYS_NUMERIC = 0;
    public const MIT_KEYS_ASSOC = 2;

    private array $sharpHeld = [];
    private int $sharpFlags = 1;

    public function __construct(int $flags = 1)
    {
        $this->sharpFlags = $flags;
    }

    public function getFlags()
    {
        return $this->sharpFlags;
    }

    public function setFlags(int $flags)
    {
        $this->sharpFlags = $flags;
    }

    public function attachIterator(Iterator $iterator, string|int|null $info = null)
    {
        if ($info === null && $this->sharpFlags & self::MIT_KEYS_ASSOC) {
            throw new \InvalidArgumentException('Sub-Iterator is associated with NULL');
        }
        foreach ($this->sharpHeld as $held) {
            if ($info !== null && $held[1] === $info) {
                throw new \InvalidArgumentException('Key duplication error');
            }
        }
        $this->sharpHeld[] = [$iterator, $info];
    }

    public function detachIterator(Iterator $iterator)
    {
        $left = [];
        foreach ($this->sharpHeld as $held) {
            if ($held[0] !== $iterator) {
                $left[] = $held;
            }
        }
        $this->sharpHeld = $left;
    }

    public function containsIterator(Iterator $iterator)
    {
        foreach ($this->sharpHeld as $held) {
            if ($held[0] === $iterator) {
                return true;
            }
        }

        return false;
    }

    public function countIterators()
    {
        return \count($this->sharpHeld);
    }

    public function rewind(): void
    {
        foreach ($this->sharpHeld as $held) {
            $held[0]->rewind();
        }
    }

    public function valid(): bool
    {
        if ($this->sharpHeld === []) {
            return false;
        }
        $all = (bool) ($this->sharpFlags & self::MIT_NEED_ALL);
        foreach ($this->sharpHeld as $held) {
            if ($held[0]->valid() !== $all) {
                return !$all;
            }
        }

        return $all;
    }

    public function next(): void
    {
        foreach ($this->sharpHeld as $held) {
            $held[0]->next();
        }
    }

    public function current(): mixed
    {
        return $this->sharpRead(true);
    }

    public function key(): mixed
    {
        return $this->sharpRead(false);
    }

    private function sharpRead(bool $values): array
    {
        $read = [];
        foreach ($this->sharpHeld as $held) {
            $value = null;
            if ($held[0]->valid()) {
                $value = $values ? $held[0]->current() : $held[0]->key();
            } elseif ($this->sharpFlags & self::MIT_NEED_ALL) {
                throw new \RuntimeException('Called ' . ($values ? 'current' : 'key') . '() with non valid sub iterator');
            }
            if ($this->sharpFlags & self::MIT_KEYS_ASSOC) {
                $read[$held[1]] = $value;
            } else {
                $read[] = $value;
            }
        }

        return $read;
    }
}
